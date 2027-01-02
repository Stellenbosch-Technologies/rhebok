use crate::contexts::embedding::local_model::serve_cmd;
use crate::contexts::embedding::reranker_server;
use crate::contexts::embedding::{
    choice, ollama, LOCAL_GEMMA_ONLY, LOCAL_PREFIX_SCHEME, LOCAL_REMOTE_CONFLICT,
    NO_LOCAL_EMBED_BUILD,
};
use crate::contexts::settings::infrastructure::check::join;
use crate::shared::domain::config::{
    Config, EmbedBackend, RerankConfig, SurfaceConfig, WeightOverrides, Weights,
};
use crate::shared::domain::field_error::FieldError;
use crate::shared::domain::ignore_list;

const LOCAL_DIMENSIONS: usize = 768;

pub const LOCAL_DIMENSIONS_MESSAGE: &str = "EmbeddingGemma-2 has 768 dimensions";

pub const LOCAL_KEEP_ALIVE: &str = "with backend = \"local\" the embed process must exit when idle; use a duration such as \"30m\"";

pub const LOCAL_KEEP_ALIVE_ZERO: &str = "with backend = \"local\" a keep_alive of 0 would make the embed process exit after every prompt; use a duration such as \"30m\"";

pub const LOCAL_KEEP_ALIVE_SHORT: &str = "with backend = \"local\" keep_alive must be at least 60s, the shortest idle time the embed process accepts; use a duration such as \"30m\"";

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

    fn rerank(&mut self, rerank: &RerankConfig) {
        if rerank.is_on() {
            if let Err(why) = http_url(&rerank.url) {
                self.fail("rerank.url", why);
            }
        }
        if rerank.start_server && reranker_server::local_address(&rerank.url).is_none() {
            self.fail(
                "rerank.start_server",
                "needs `url` to be an http address on this computer, such as \
                 http://127.0.0.1:18088"
                    .to_string(),
            );
        }
        self.not_blank("rerank.model", &rerank.model);
        self.between("rerank.weight", rerank.weight.into(), 0.0, 1.0);
        self.between("rerank.timeout_ms", rerank.timeout_ms.into(), 1.0, 4000.0);
        self.between(
            "rerank.hook_threshold",
            rerank.hook_threshold.into(),
            0.0,
            1.0,
        );
        self.between(
            "rerank.mcp_threshold",
            rerank.mcp_threshold.into(),
            0.0,
            1.0,
        );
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
            if ollama::PrefixScheme::parse(scheme).is_none() {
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
        if embed.model != choice::GEMMA.model {
            self.fail("embed.backend", LOCAL_GEMMA_ONLY.into());
        }
        if embed.remote.is_some() {
            self.fail("embed.backend", LOCAL_REMOTE_CONFLICT.into());
        }
        let explicit_scheme = embed
            .prefix_scheme
            .as_deref()
            .and_then(ollama::PrefixScheme::parse);
        if explicit_scheme.is_some_and(|s| s != ollama::PrefixScheme::Gemma) {
            self.fail("embed.prefix_scheme", LOCAL_PREFIX_SCHEME.into());
        }
        if embed.dimensions > LOCAL_DIMENSIONS {
            self.fail("embed.dimensions", LOCAL_DIMENSIONS_MESSAGE.into());
        }
        match embed.keep_alive.as_duration() {
            Ok(Some(limit)) if limit.is_zero() => {
                self.fail("embed.keep_alive", LOCAL_KEEP_ALIVE_ZERO.into());
            }
            Ok(Some(limit)) if limit < serve_cmd::SHORTEST_IDLE => {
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
            if let Err(why) = ignore_list::Entry::parse(entry) {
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

pub(crate) fn range_errors(cfg: &Config, unreadable: &[String]) -> Vec<FieldError> {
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
    ranges.rerank(&cfg.rerank);
    ranges.backup(cfg);
    ranges.sources(cfg);
    ranges.ignore(cfg);
    ranges.errors
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::domain::config::KeepAlive;

    fn local_config() -> Config {
        let mut cfg = Config::default();
        cfg.embed.backend = EmbedBackend::Local;
        cfg.embed.model = crate::contexts::embedding::choice::GEMMA.model.to_string();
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
        cfg.embed.remote = Some(crate::shared::infrastructure::env_file::RemoteEmbed {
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
}
