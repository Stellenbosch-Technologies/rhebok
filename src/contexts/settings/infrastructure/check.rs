use crate::contexts::settings::infrastructure::ranges::{entity_switch_conflicts, range_errors};
use crate::contexts::settings::schema::{config_schema, Node};
use crate::shared::domain::config::Config;
use crate::shared::domain::field_error::FieldError;
use crate::shared::domain::project_rules::{self, validate_rules, PROJECT_KEYS, SLICE_KEYS};
use std::collections::BTreeMap;
use toml_edit::{Document, Item, TableLike};

const MAX_TYPE_ERRORS: usize = 64;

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
        if !dir.join(project_rules::SLICE_FILE).is_file() {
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

pub(crate) fn join(prefix: &str, key: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_backend_keys_are_known_to_config_check() {
        let errors = check("[embed]\nbackend = \"ollama\"\nindex_backend = \"auto\"\n");
        assert_eq!(errors, Vec::new());
    }

    #[test]
    fn rhebok_starts_a_reranker_only_on_this_computer() {
        let paths =
            |text: &str| -> Vec<String> { check(text).into_iter().map(|e| e.path).collect() };
        let started = |url: &str| format!("[rerank]\nstart_server = true\nurl = \"{url}\"\n");
        assert_eq!(
            paths(&started("http://127.0.0.1:18088")),
            Vec::<String>::new()
        );
        for url in ["", "http://192.168.1.4:18088"] {
            assert_eq!(paths(&started(url)), ["rerank.start_server"], "{url}");
        }
    }

    #[test]
    fn a_reranker_with_settings_out_of_range_names_each_of_them() {
        let paths =
            |text: &str| -> Vec<String> { check(text).into_iter().map(|e| e.path).collect() };
        assert_eq!(
            paths("[rerank]\nurl = \"http://127.0.0.1:8088\"\nscale = \"logit\"\n"),
            Vec::<String>::new()
        );
        assert_eq!(
            paths(
                "[rerank]\nurl = \"nowhere\"\nmodel = \" \"\nweight = 1.5\n\
                 timeout_ms = 9000\nhook_threshold = -1.0\nmcp_threshold = 2.0\n"
            ),
            [
                "rerank.url",
                "rerank.model",
                "rerank.weight",
                "rerank.timeout_ms",
                "rerank.hook_threshold",
                "rerank.mcp_threshold"
            ]
        );
    }
}
