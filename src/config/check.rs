use super::schema::{config_schema, Node};
use super::{Config, EmbedBackend, SurfaceConfig, WeightOverrides, Weights};
use serde::Serialize;
use std::collections::BTreeMap;
use toml_edit::{Document, Item, TableLike};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FieldError {
    pub path: String,
    pub message: String,
    pub line: Option<usize>,
}

impl FieldError {
    pub fn new(path: impl Into<String>, message: impl Into<String>) -> FieldError {
        FieldError {
            path: path.into(),
            message: message.into(),
            line: None,
        }
    }

    fn at_line(mut self, line: Option<usize>) -> FieldError {
        self.line = line;
        self
    }

    pub fn same_problem(&self, other: &FieldError) -> bool {
        self.path == other.path && self.message == other.message
    }
}

impl std::fmt::Display for FieldError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(line) = self.line {
            write!(f, "line {line}: ")?;
        }
        if self.path.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.path, self.message)
        }
    }
}

const MAX_TYPE_ERRORS: usize = 64;

const LOCAL_DIMENSIONS: usize = 768;

pub const LOCAL_GEMMA_ONLY: &str = "\"local\" runs EmbeddingGemma-2 only; set model = \"embeddinggemma-2:270m-bf16-text\" and re-index";
pub const LOCAL_REMOTE_CONFLICT: &str =
    "\"local\" and RHEBOK_EMBED_URL both choose the embedder; remove one";
pub const LOCAL_DIMENSIONS_MESSAGE: &str = "EmbeddingGemma-2 has 768 dimensions";
pub const LOCAL_KEEP_ALIVE: &str = "with backend = \"local\" the embed process must exit when idle; use a duration such as \"30m\"";
pub const LOCAL_KEEP_ALIVE_ZERO: &str = "with backend = \"local\" a keep_alive of 0 would make the embed process exit after every prompt; use a duration such as \"30m\"";
pub const LOCAL_KEEP_ALIVE_SHORT: &str = "with backend = \"local\" keep_alive must be at least 60s, the shortest idle time the embed process accepts; use a duration such as \"30m\"";
pub const NO_LOCAL_EMBED_BUILD: &str = "this build of rhebok has no local embedding";
pub const LOCAL_PREFIX_SCHEME: &str = "\"local\" embeds with EmbeddingGemma-2's own prefixes; remove prefix_scheme or set it to \"gemma\"";

pub fn entity_switch_conflicts(cfg: &Config) -> Vec<FieldError> {
    let entities = &cfg.entities;
    let mut conflicts = Vec::new();
    if entities.link && !entities.enabled {
        conflicts.push(FieldError::new(
            "entities.link",
            "is on but entities.enabled is off, so no entities exist to link",
        ));
    }
    if entities.match_query && !entities.enabled {
        conflicts.push(FieldError::new(
            "entities.match",
            "is on but entities.enabled is off, so no entities exist to match",
        ));
    }
    conflicts
}

pub fn tolerated_conflicts(text: &str) -> Vec<FieldError> {
    strict_parse(text)
        .0
        .map(|cfg| entity_switch_conflicts(&cfg))
        .unwrap_or_default()
}

pub fn check(text: &str) -> Vec<FieldError> {
    let doc = match Document::parse(text.to_string()) {
        Ok(doc) => doc,
        Err(e) => return vec![syntax_error(text, &e)],
    };
    let mut errors = Vec::new();
    if let Some(root) = config_schema().children() {
        unknown_keys(doc.as_table(), root, "", text, &mut errors);
    }
    let (parsed, type_errors) = strict_parse(text);
    let unreadable: Vec<String> = type_errors.iter().map(|e| e.path.clone()).collect();
    errors.extend(type_errors.into_iter().map(|e| {
        let line = line_of_path(&doc, text, &e.path).or(e.line);
        e.at_line(line)
    }));
    if let Some(cfg) = parsed {
        errors.extend(range_errors(&cfg, &unreadable).into_iter().map(|e| {
            let line = line_of_path(&doc, text, &e.path);
            e.at_line(line)
        }));
        errors.extend(project_errors(&doc, &cfg).into_iter().map(|e| {
            let line = line_of_path(&doc, text, &e.path);
            e.at_line(line)
        }));
    }
    errors
}

fn unknown_project_keys(
    table: &dyn TableLike,
    prefix: &str,
    noun: &str,
    allowed: &[&str],
) -> Vec<FieldError> {
    table
        .iter()
        .filter(|(key, _)| !allowed.contains(key))
        .map(|(key, _)| {
            FieldError::new(
                join(prefix, key),
                format!("unknown key `{key}`; a {noun} takes {}", allowed.join(", ")),
            )
        })
        .collect()
}

fn project_errors(doc: &Document<String>, cfg: &Config) -> Vec<FieldError> {
    use crate::project::{validate_rules, PROJECT_KEYS, SLICE_KEYS};
    let mut errors = Vec::new();
    if let Some(projects) = doc.as_table().get("projects").and_then(Item::as_table_like) {
        for (name, item) in projects.iter() {
            let prefix = format!("projects.{name}");
            let Some(table) = item.as_table_like() else {
                continue;
            };
            errors.extend(unknown_project_keys(
                table,
                &prefix,
                "project",
                PROJECT_KEYS,
            ));
            if let Some(slices) = table.get("slices").and_then(Item::as_table_like) {
                for (slice, item) in slices.iter() {
                    if let Some(t) = item.as_table_like() {
                        errors.extend(unknown_project_keys(
                            t,
                            &format!("{prefix}.slices.{slice}"),
                            "slice",
                            SLICE_KEYS,
                        ));
                    }
                }
            }
        }
    }
    for (name, project) in &cfg.projects {
        let prefix = format!("projects.{name}");
        for message in validate_rules(&prefix, &project.include, &project.exclude) {
            let (path, message) = message.split_once(": ").unwrap_or((&prefix, &message));
            errors.push(FieldError::new(path, message));
        }
        for (slice, rules) in &project.slices {
            let slice_prefix = format!("{prefix}.slices.{slice}");
            for message in validate_rules(&slice_prefix, &rules.include, &rules.exclude) {
                let (path, message) = message
                    .split_once(": ")
                    .unwrap_or((&slice_prefix, &message));
                errors.push(FieldError::new(path, message));
            }
        }
        if project.roots.is_empty() {
            errors.push(FieldError::new(
                format!("{prefix}.roots"),
                "a project needs at least one root directory to be selected by",
            ));
        }
        for import in &project.imports {
            let local = import.split_once(':').is_some_and(|(p, s)| {
                cfg.projects
                    .get(p)
                    .is_some_and(|other| other.slices.contains_key(s))
            });
            if !local && !cfg.mounts.contains_key(import) {
                errors.push(FieldError::new(
                    format!("{prefix}.imports"),
                    format!(
                        "`{import}` names neither a `<project>:<slice>` in this config nor a mount"
                    ),
                ));
            }
        }
    }
    for (name, mount) in &cfg.mounts {
        let dir = Config::expand_tilde_path(&mount.path);
        if !dir.join(crate::project::SLICE_FILE).is_file() {
            errors.push(FieldError::new(
                format!("mounts.{name}.path"),
                format!("{} is not an exported rhebok slice", dir.display()),
            ));
        }
    }
    errors
}

pub fn syntax_error(text: &str, error: &toml_edit::TomlError) -> FieldError {
    let line = error.span().map(|span| line_at(text, span.start));
    let message = error.message().trim();
    let detail = match (message, error.span().and_then(|span| text.get(span))) {
        ("duplicate key", Some(key)) if !key.trim().is_empty() => {
            format!("duplicate key `{}`", key.trim())
        }
        _ => message.to_string(),
    };
    FieldError::new("", format!("TOML syntax error: {detail}")).at_line(line)
}

fn line_at(text: &str, offset: usize) -> usize {
    text.as_bytes()[..offset.min(text.len())]
        .iter()
        .filter(|b| **b == b'\n')
        .count()
        + 1
}

fn join(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_string()
    } else {
        format!("{prefix}.{key}")
    }
}

fn unknown_keys(
    table: &dyn TableLike,
    schema: &BTreeMap<String, Node>,
    prefix: &str,
    text: &str,
    out: &mut Vec<FieldError>,
) {
    for (key, item) in table.iter() {
        let path = join(prefix, key);
        match schema.get(key) {
            None => {
                let line = table
                    .key(key)
                    .and_then(|k| k.span())
                    .map(|span| line_at(text, span.start));
                out.push(FieldError::new(&path, unknown_key_message(key, schema)).at_line(line));
            }
            Some(Node::Table(children)) => {
                if let Some(inner) = item.as_table_like() {
                    unknown_keys(inner, children, &path, text, out);
                }
            }
            Some(Node::Leaf(_)) => {}
        }
    }
}

fn unknown_key_message(key: &str, siblings: &BTreeMap<String, Node>) -> String {
    let suggestion = closest_sibling(key, siblings)
        .map(|s| format!("`{s}`"))
        .or_else(|| same_name_elsewhere(key));
    match suggestion {
        Some(s) => format!("unknown key `{key}`; did you mean {s}?"),
        None => format!("unknown key `{key}`"),
    }
}

fn closest_sibling<'a>(key: &str, siblings: &'a BTreeMap<String, Node>) -> Option<&'a str> {
    let budget = (key.chars().count() / 3).max(1);
    siblings
        .keys()
        .map(|candidate| (strsim::damerau_levenshtein(key, candidate), candidate))
        .filter(|(distance, _)| *distance <= budget)
        .min()
        .map(|(_, candidate)| candidate.as_str())
}

fn same_name_elsewhere(key: &str) -> Option<String> {
    let budget = (key.chars().count() / 3).max(1);
    let scored: Vec<(usize, String)> = config_schema()
        .leaf_paths()
        .into_iter()
        .filter(|path| path.contains('.'))
        .filter_map(|path| {
            let last = path.rsplit('.').next()?;
            let distance = strsim::damerau_levenshtein(key, last);
            (distance <= budget).then_some((distance, path))
        })
        .collect();
    let best = scored.iter().map(|(distance, _)| *distance).min()?;
    let matches: Vec<String> = scored
        .into_iter()
        .filter(|(distance, _)| *distance == best)
        .map(|(_, path)| format!("`{path}`"))
        .collect();
    Some(matches.join(" or "))
}

fn strict_parse(text: &str) -> (Option<Config>, Vec<FieldError>) {
    let mut remaining = text.to_string();
    let mut errors = Vec::new();
    for _ in 0..MAX_TYPE_ERRORS {
        let error = match toml::from_str::<Config>(&remaining) {
            Ok(cfg) => return (Some(cfg), errors),
            Err(e) => e,
        };
        let Ok(doc) = Document::parse(remaining.clone()) else {
            break;
        };
        let line = error.span().map(|span| line_at(&remaining, span.start));
        let located = error
            .span()
            .and_then(|span| path_at(doc.as_table(), span.start))
            .filter(|path| !path.is_empty());
        let message = error.message().trim().to_string();
        let Some(path) = located else {
            errors.push(FieldError::new("", message).at_line(line));
            break;
        };
        errors.push(FieldError::new(path.join("."), message).at_line(line));
        let mut editable = doc.into_mut();
        remove_path(editable.as_table_mut(), &path);
        remaining = editable.to_string();
    }
    (None, errors)
}

fn path_at(table: &dyn TableLike, offset: usize) -> Option<Vec<String>> {
    for (key, item) in table.iter() {
        let key_start = table.key(key).and_then(|k| k.span()).map(|s| s.start);
        match item {
            Item::Table(inner) => {
                if let Some(mut path) = path_at(inner, offset) {
                    path.insert(0, key.to_string());
                    return Some(path);
                }
                if inner.span().is_some_and(|s| s.contains(&offset)) {
                    return Some(vec![key.to_string()]);
                }
            }
            Item::Value(value) => {
                let end = value.span().map(|s| s.end);
                let within = matches!((key_start, end), (Some(start), Some(end)) if (start..end).contains(&offset));
                if !within {
                    continue;
                }
                if let Some(inline) = value.as_inline_table() {
                    if let Some(mut path) = path_at(inline, offset) {
                        path.insert(0, key.to_string());
                        return Some(path);
                    }
                }
                return Some(vec![key.to_string()]);
            }
            Item::ArrayOfTables(array) => {
                if array.span().is_some_and(|s| s.contains(&offset)) {
                    return Some(vec![key.to_string()]);
                }
            }
            Item::None => {}
        }
    }
    None
}

fn remove_path(table: &mut dyn TableLike, path: &[String]) {
    match path {
        [] => {}
        [leaf] => {
            table.remove(leaf);
        }
        [head, rest @ ..] => {
            if let Some(inner) = table.get_mut(head).and_then(Item::as_table_like_mut) {
                remove_path(inner, rest);
            }
        }
    }
}

fn line_of_path(doc: &Document<String>, text: &str, path: &str) -> Option<usize> {
    let mut table: &dyn TableLike = doc.as_table();
    let mut line = None;
    for segment in path.split('.') {
        let (key, item) = table.get_key_value(segment)?;
        line = key.span().map(|span| line_at(text, span.start)).or(line);
        match item.as_table_like() {
            Some(inner) => table = inner,
            None => break,
        }
    }
    line
}

struct Ranges<'a> {
    errors: Vec<FieldError>,
    unreadable: &'a [String],
}

impl Ranges<'_> {
    fn written_but_unreadable(&self, table: &str) -> bool {
        let nested = format!("{table}.");
        self.unreadable
            .iter()
            .any(|path| path == table || path.starts_with(&nested))
    }

    fn fail(&mut self, path: &str, message: String) {
        self.errors.push(FieldError::new(path, message));
    }

    fn between(&mut self, path: &str, value: f64, low: f64, high: f64) {
        if !(low..=high).contains(&value) {
            self.fail(
                path,
                format!("must be between {low} and {high}, got {value}"),
            );
        }
    }

    fn at_least(&mut self, path: &str, value: f64, low: f64) {
        if value.is_nan() || value < low {
            self.fail(path, format!("must be at least {low}, got {value}"));
        }
    }

    fn above(&mut self, path: &str, value: f64, low: f64) {
        if value.is_nan() || value <= low {
            self.fail(path, format!("must be greater than {low}, got {value}"));
        }
    }

    fn not_blank(&mut self, path: &str, value: &str) {
        if value.trim().is_empty() {
            self.fail(path, "must not be empty".to_string());
        }
    }

    fn surface(&mut self, name: &str, surface: &SurfaceConfig) {
        if let Some(quality) = surface.quality {
            self.between(&format!("{name}.quality"), quality.into(), 0.0, 4.0);
        }
        self.between(
            &format!("{name}.threshold"),
            surface.threshold.into(),
            0.0,
            1.0,
        );
        self.at_least(
            &format!("{name}.max_tokens"),
            surface.max_tokens as f64,
            1.0,
        );
        self.weight_overrides(&format!("{name}.weights"), &surface.weights);
    }

    fn weight_overrides(&mut self, prefix: &str, overrides: &WeightOverrides) {
        let named = [
            ("authority", overrides.authority),
            ("markdown", overrides.markdown),
            ("pdf", overrides.pdf),
            ("web", overrides.web),
            ("transcript", overrides.transcript),
            ("memory", overrides.memory),
            ("current", overrides.current),
            ("investigating", overrides.investigating),
            ("proposed", overrides.proposed),
            ("superseded", overrides.superseded),
        ];
        for (key, value) in named {
            if let Some(value) = value {
                self.at_least(&join(prefix, key), value.into(), 0.0);
            }
        }
        if let Some(value) = overrides.rare_word {
            self.between(&join(prefix, "rare_word"), value.into(), 0.0, 1.0);
        }
    }

    fn weights(&mut self, weights: &Weights) {
        let named = [
            ("authority", weights.authority),
            ("markdown", weights.markdown),
            ("pdf", weights.pdf),
            ("web", weights.web),
            ("transcript", weights.transcript),
            ("memory", weights.memory),
            ("current", weights.current),
            ("investigating", weights.investigating),
            ("proposed", weights.proposed),
            ("superseded", weights.superseded),
        ];
        for (key, value) in named {
            self.at_least(&join("weights", key), value.into(), 0.0);
        }
        self.between("weights.rare_word", weights.rare_word.into(), 0.0, 1.0);
        let decay = &weights.decay;
        self.at_least("weights.decay.grace_days", decay.grace_days.into(), 0.0);
        self.above(
            "weights.decay.half_life_days",
            decay.half_life_days.into(),
            0.0,
        );
        self.between("weights.decay.floor", decay.floor.into(), 0.0, 1.0);
    }

    fn embed(&mut self, cfg: &Config) {
        self.embed_on(cfg);
    }

    fn embed_on(&mut self, cfg: &Config) {
        let embed = &cfg.embed;
        self.not_blank("embed.model", &embed.model);
        self.not_blank("embed.enrich_model", &embed.enrich_model);
        self.at_least("embed.dimensions", embed.dimensions as f64, 1.0);
        self.at_least("embed.concurrency", embed.concurrency as f64, 1.0);
        self.at_least("embed.batch", embed.batch as f64, 1.0);
        self.at_least("embed.chunk_tokens", embed.chunk_tokens as f64, 1.0);
        if let Err(why) = http_url(&embed.ollama_url) {
            self.fail("embed.ollama_url", why);
        }
        if let Some(scheme) = &embed.prefix_scheme {
            if crate::embed::ollama::PrefixScheme::parse(scheme).is_none() {
                self.fail(
                    "embed.prefix_scheme",
                    format!("`{scheme}` is not one of qwen3, nomic, e5, gemma, plain"),
                );
            }
        }
        if embed.backend == EmbedBackend::Local {
            self.local_backend(cfg);
        }
    }

    fn local_backend(&mut self, cfg: &Config) {
        let embed = &cfg.embed;
        if !cfg!(feature = "local-embed") {
            self.fail("embed.backend", NO_LOCAL_EMBED_BUILD.into());
        }
        if embed.model != crate::embed::choice::GEMMA.model {
            self.fail("embed.backend", LOCAL_GEMMA_ONLY.into());
        }
        if embed.remote.is_some() {
            self.fail("embed.backend", LOCAL_REMOTE_CONFLICT.into());
        }
        let explicit_scheme = embed
            .prefix_scheme
            .as_deref()
            .and_then(crate::embed::ollama::PrefixScheme::parse);
        if explicit_scheme.is_some_and(|s| s != crate::embed::ollama::PrefixScheme::Gemma) {
            self.fail("embed.prefix_scheme", LOCAL_PREFIX_SCHEME.into());
        }
        if embed.dimensions > LOCAL_DIMENSIONS {
            self.fail("embed.dimensions", LOCAL_DIMENSIONS_MESSAGE.into());
        }
        match embed.keep_alive.as_duration() {
            Ok(Some(limit)) if limit.is_zero() => {
                self.fail("embed.keep_alive", LOCAL_KEEP_ALIVE_ZERO.into());
            }
            Ok(Some(limit)) if limit < crate::local::serve_cmd::SHORTEST_IDLE => {
                self.fail("embed.keep_alive", LOCAL_KEEP_ALIVE_SHORT.into());
            }
            Ok(Some(_)) => {}
            _ => self.fail("embed.keep_alive", LOCAL_KEEP_ALIVE.into()),
        }
    }

    fn pdf(&mut self, cfg: &Config) {
        self.between(
            "pdf.ocr_min_confidence",
            cfg.pdf.ocr_min_confidence.into(),
            0.0,
            1.0,
        );
        self.above("pdf.dpi", cfg.pdf.dpi.into(), 0.0);
        self.above("pdf.ocr_timeout_secs", cfg.pdf.ocr_timeout_secs as f64, 0.0);
    }

    fn entities(&mut self, cfg: &Config) {
        self.errors.extend(entity_switch_conflicts(cfg));
    }

    fn memory(&mut self, cfg: &Config) {
        let memory = &cfg.memory;
        self.at_least(
            "memory.lessons_max_tokens",
            memory.lessons_max_tokens as f64,
            1.0,
        );
        self.between(
            "memory.min_confidence",
            memory.min_confidence.into(),
            0.0,
            100.0,
        );
        self.between(
            "memory.duplicate_similarity",
            memory.duplicate_similarity.into(),
            0.0,
            1.0,
        );
        self.at_least(
            "memory.episode_half_life_days",
            memory.episode_half_life_days.into(),
            0.0,
        );
        self.between(
            "memory.episode_decay_floor",
            memory.episode_decay_floor.into(),
            0.0,
            1.0,
        );
        self.at_least(
            "memory.distill_after_hours",
            memory.distill_after_hours.into(),
            0.0,
        );
        self.not_blank("memory.distill_model", &memory.distill_model);
        self.at_least("memory.max_memories", memory.max_memories as f64, 1.0);
    }

    fn backup(&mut self, cfg: &Config) {
        let backup = &cfg.backup;
        self.at_least(
            "backup.keep_generations",
            backup.keep_generations as f64,
            1.0,
        );
        self.at_least("backup.keep_index", backup.keep_index as f64, 1.0);
        if backup.enabled && backup.targets.is_empty() {
            self.fail(
                "backup.targets",
                "backup is enabled but lists no targets, so nothing is backed up".to_string(),
            );
        }
        for target in &backup.targets {
            match target.as_str() {
                "s3" if backup.s3.is_none() && !self.written_but_unreadable("backup.s3") => self
                    .fail(
                        "backup.targets",
                        "lists \"s3\" but there is no [backup.s3] table".to_string(),
                    ),
                "drive"
                    if backup.drive.is_none() && !self.written_but_unreadable("backup.drive") =>
                {
                    self.fail(
                        "backup.targets",
                        "lists \"drive\" but there is no [backup.drive] table".to_string(),
                    )
                }
                "s3" | "drive" => {}
                other => self.fail(
                    "backup.targets",
                    format!("unknown target `{other}`; supported targets are \"s3\" and \"drive\""),
                ),
            }
        }
    }

    fn ignore(&mut self, cfg: &Config) {
        for entry in &cfg.ignore {
            if let Err(why) = crate::ignore_list::Entry::parse(entry) {
                self.fail("ignore", why);
            }
        }
    }

    fn sources(&mut self, cfg: &Config) {
        for source in &cfg.sources {
            let expanded = Config::expand_tilde_path(source);
            if !expanded.exists() {
                self.fail(
                    "sources",
                    format!(
                        "`{}` does not exist, and `rhebok index` refuses to run until it does",
                        expanded.display()
                    ),
                );
            } else if !expanded.is_dir() && !expanded.is_file() {
                self.fail(
                    "sources",
                    format!("`{}` is not a file or a directory", expanded.display()),
                );
            }
        }
    }
}

fn http_url(raw: &str) -> Result<(), String> {
    match url::Url::parse(raw) {
        Ok(u) if matches!(u.scheme(), "http" | "https") && u.host().is_some() => Ok(()),
        Ok(u) => Err(format!(
            "`{raw}` must be an http:// or https:// URL, not {}://",
            u.scheme()
        )),
        Err(e) => Err(format!("`{raw}` is not a URL: {e}")),
    }
}

pub fn endpoint_url_problem(raw: &str) -> Option<String> {
    http_url(raw).err()
}

fn range_errors(cfg: &Config, unreadable: &[String]) -> Vec<FieldError> {
    let mut ranges = Ranges {
        errors: Vec::new(),
        unreadable,
    };
    ranges.surface("hook", &cfg.hook);
    ranges.surface("mcp", &cfg.mcp);
    ranges.weights(&cfg.weights);
    ranges.embed(cfg);
    ranges.pdf(cfg);
    ranges.memory(cfg);
    ranges.entities(cfg);
    ranges.backup(cfg);
    ranges.sources(cfg);
    ranges.ignore(cfg);
    ranges.errors
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::KeepAlive;

    fn local_config() -> Config {
        let mut cfg = Config::default();
        cfg.embed.backend = EmbedBackend::Local;
        cfg.embed.model = crate::embed::choice::GEMMA.model.to_string();
        cfg
    }

    fn embed_errors(cfg: &Config) -> Vec<FieldError> {
        let mut ranges = Ranges {
            errors: Vec::new(),
            unreadable: &[],
        };
        ranges.embed_on(cfg);
        ranges.errors
    }

    fn backend_errors(cfg: &Config) -> Vec<FieldError> {
        embed_errors(cfg)
            .into_iter()
            .filter(|e| e.path.starts_with("embed.backend") || e.path == "embed.keep_alive")
            .collect()
    }

    #[test]
    fn local_backend_is_refused_for_qwen3() {
        let mut cfg = local_config();
        cfg.embed.model = "qwen3-embedding:0.6b".into();
        let errors = embed_errors(&cfg);
        assert!(errors
            .iter()
            .any(|e| e.path == "embed.backend"
                && e.message.contains("embeddinggemma-2:270m-bf16-text")));
    }

    #[test]
    fn local_backend_refuses_a_keep_alive_of_forever() {
        for forever in [
            KeepAlive::Seconds(-1),
            KeepAlive::from("-1m"),
            KeepAlive::from("soon"),
        ] {
            let mut cfg = local_config();
            cfg.embed.keep_alive = forever;
            let errors = embed_errors(&cfg);
            assert!(
                errors.iter().any(|e| e.path == "embed.keep_alive"),
                "{errors:?}"
            );
        }
    }

    #[test]
    fn local_backend_refuses_a_keep_alive_of_zero() {
        for zero in [KeepAlive::from("0"), KeepAlive::Seconds(0)] {
            let mut cfg = local_config();
            cfg.embed.keep_alive = zero;
            let errors = embed_errors(&cfg);
            assert!(
                errors
                    .iter()
                    .any(|e| e.path == "embed.keep_alive" && e.message == LOCAL_KEEP_ALIVE_ZERO),
                "{errors:?}"
            );
        }
    }

    #[test]
    fn local_backend_refuses_a_keep_alive_under_a_minute_and_names_the_minimum() {
        for short in [
            KeepAlive::Seconds(1),
            KeepAlive::Seconds(59),
            KeepAlive::from("59s"),
            KeepAlive::from("30s"),
        ] {
            let mut cfg = local_config();
            cfg.embed.keep_alive = short.clone();
            let errors = embed_errors(&cfg);
            assert!(
                errors
                    .iter()
                    .any(|e| e.path == "embed.keep_alive" && e.message == LOCAL_KEEP_ALIVE_SHORT),
                "{short:?}: {errors:?}"
            );
        }
        assert!(LOCAL_KEEP_ALIVE_SHORT.contains("60s"));
        for enough in [KeepAlive::from("1m"), KeepAlive::Seconds(60)] {
            let mut cfg = local_config();
            cfg.embed.keep_alive = enough;
            assert!(
                !embed_errors(&cfg)
                    .iter()
                    .any(|e| e.path == "embed.keep_alive"),
                "a minute is enough"
            );
        }
    }

    #[test]
    fn ollama_backend_accepts_a_keep_alive_under_a_minute() {
        let mut cfg = Config::default();
        cfg.embed.keep_alive = KeepAlive::from("30s");
        assert_eq!(backend_errors(&cfg), Vec::new());
    }

    #[test]
    fn ollama_backend_accepts_a_keep_alive_of_zero() {
        let mut cfg = Config::default();
        cfg.embed.keep_alive = KeepAlive::from("0");
        assert_eq!(backend_errors(&cfg), Vec::new());
    }

    #[test]
    fn local_backend_refuses_a_remote_and_too_many_dimensions() {
        let mut cfg = local_config();
        cfg.embed.remote = Some(crate::env_file::RemoteEmbed {
            url: "http://example.test".into(),
            model: "m".into(),
            token: None,
        });
        cfg.embed.dimensions = 1024;
        let errors = embed_errors(&cfg);
        assert!(errors.iter().any(|e| e.message == LOCAL_REMOTE_CONFLICT));
        assert!(errors
            .iter()
            .any(|e| e.path == "embed.dimensions" && e.message == LOCAL_DIMENSIONS_MESSAGE));
    }

    #[test]
    fn local_backend_refuses_a_prefix_scheme_other_than_gemmas() {
        for other in ["plain", "none", "qwen3", "nomic", "e5"] {
            let mut cfg = local_config();
            cfg.embed.prefix_scheme = Some(other.to_string());
            let errors = embed_errors(&cfg);
            assert!(
                errors
                    .iter()
                    .any(|e| e.path == "embed.prefix_scheme" && e.message == LOCAL_PREFIX_SCHEME),
                "{other}: {errors:?}"
            );
        }
    }

    #[test]
    #[cfg(feature = "local-embed")]
    fn local_backend_accepts_gemmas_own_prefix_scheme_named_explicitly() {
        for gemma in ["gemma", "embeddinggemma"] {
            let mut cfg = local_config();
            cfg.embed.prefix_scheme = Some(gemma.to_string());
            assert_eq!(embed_errors(&cfg), Vec::new(), "{gemma}");
        }
    }

    #[test]
    fn ollama_backend_accepts_any_prefix_scheme_with_gemma() {
        let mut cfg = local_config();
        cfg.embed.backend = EmbedBackend::Ollama;
        cfg.embed.prefix_scheme = Some("plain".to_string());
        assert_eq!(embed_errors(&cfg), Vec::new());
    }

    #[test]
    #[cfg(feature = "local-embed")]
    fn local_backend_with_gemma_on_macos_is_clean() {
        assert_eq!(embed_errors(&local_config()), Vec::new());
    }

    #[test]
    #[cfg(not(feature = "local-embed"))]
    fn a_build_without_local_embed_refuses_the_local_backend() {
        let errors = embed_errors(&local_config());
        assert!(errors.iter().any(|e| e.message == NO_LOCAL_EMBED_BUILD));
    }

    #[test]
    fn ollama_backend_ignores_every_local_rule() {
        let mut cfg = Config::default();
        cfg.embed.keep_alive = KeepAlive::Seconds(-1);
        assert_eq!(backend_errors(&cfg), Vec::new());
    }

    #[test]
    fn the_backend_keys_are_known_to_config_check() {
        let errors = check("[embed]\nbackend = \"ollama\"\nindex_backend = \"auto\"\n");
        assert_eq!(errors, Vec::new());
    }
}
