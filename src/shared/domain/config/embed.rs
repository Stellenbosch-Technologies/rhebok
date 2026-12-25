use crate::shared::domain::remote_embed;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EmbedBackend {
    #[default]
    Ollama,
    Local,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IndexBackend {
    #[default]
    Auto,
    Ollama,
    Local,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbedConfig {
    #[serde(default)]
    pub backend: EmbedBackend,
    #[serde(default)]
    pub index_backend: IndexBackend,
    #[serde(default = "default_embed_model")]
    pub model: String,
    /// No upper bound is enforced here. A value above the model's native
    /// width (1024 for the default `qwen3-embedding:0.6b`) is not caught at
    /// config-parse time — the embedder rejects it at call time instead, with
    /// an actionable error naming the model's actual dimensionality (see
    /// `OllamaEmbedder::call_with`'s `floats.len() >= self.dims` check).
    #[serde(default = "default_dimensions")]
    pub dimensions: usize,
    #[serde(default = "default_ollama")]
    pub ollama_url: String,
    #[serde(default = "default_keep_alive")]
    pub keep_alive: KeepAlive,
    #[serde(default = "default_start_ollama")]
    pub start_ollama: bool,
    /// How many documents to chunk and embed at once.
    ///
    /// Embedding is a network round-trip to Ollama and was strictly sequential,
    /// so the indexer spent nearly all of its time waiting. Writes stay on one
    /// thread — the store connection is not shareable — but the waiting does
    /// not have to. Beyond about 4 the limit becomes Ollama's own parallelism
    /// (`OLLAMA_NUM_PARALLEL`), not ours.
    #[serde(default = "default_concurrency")]
    pub concurrency: usize,
    /// Chunks per embedding request. Fewer, larger requests mean less
    /// per-request overhead, bounded by Ollama's batch size (`-ub`).
    #[serde(default = "default_batch")]
    pub batch: usize,
    /// Target chunk size, in approximate tokens (4 chars each — see `Chunker`).
    ///
    /// This is the single biggest lever on indexing time, because it decides
    /// how many embedding round-trips the corpus needs: doubling it roughly
    /// halves them. It trades against retrieval precision — a bigger chunk
    /// matches more queries but pins the answer down less exactly — and
    /// changing it invalidates the index.
    #[serde(default = "default_chunk_tokens")]
    pub chunk_tokens: usize,
    /// Override the document/query prefix scheme picked from the model name.
    /// One of `qwen3`, `nomic`, `e5`, `gemma`, `plain`. Changing it invalidates the index.
    #[serde(default)]
    pub prefix_scheme: Option<String>,
    /// Opt-in LLM context blurb per chunk (Task 12).
    #[serde(default)]
    pub contextual: bool,
    #[serde(default)]
    pub summarize_long_documents: bool,
    #[serde(default = "default_long_document_chunks")]
    pub long_document_chunks: usize,
    #[serde(default = "default_enrich_model")]
    pub enrich_model: String,
    #[serde(skip)]
    pub remote: Option<remote_embed::RemoteEmbed>,
    #[serde(skip)]
    pub remote_error: Option<String>,
}

fn default_embed_model() -> String {
    "qwen3-embedding:0.6b".into()
}

fn default_chunk_tokens() -> usize {
    512
}

fn default_concurrency() -> usize {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    concurrency_for_cores(cores)
}

fn concurrency_for_cores(cores: usize) -> usize {
    (cores / 2).clamp(1, 4)
}

fn default_batch() -> usize {
    32
}

fn default_dimensions() -> usize {
    512
}

fn default_ollama() -> String {
    "http://localhost:11434".into()
}

fn default_start_ollama() -> bool {
    true
}

fn default_keep_alive() -> KeepAlive {
    KeepAlive::from("30m")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum KeepAlive {
    Seconds(i64),
    Duration(String),
}

impl From<&str> for KeepAlive {
    fn from(duration: &str) -> Self {
        KeepAlive::Duration(duration.to_string())
    }
}

impl KeepAlive {
    pub fn as_duration(&self) -> Result<Option<std::time::Duration>, String> {
        match self {
            KeepAlive::Seconds(seconds) if *seconds < 0 => Ok(None),
            KeepAlive::Seconds(seconds) => {
                Ok(Some(std::time::Duration::from_secs(*seconds as u64)))
            }
            KeepAlive::Duration(text) => parse_go_duration(text),
        }
    }
}

fn parse_go_duration(text: &str) -> Result<Option<std::time::Duration>, String> {
    let invalid = || format!("`{text}` is not a duration such as \"30m\" or \"1h30m\"");
    let trimmed = text.trim();
    let (negative, rest) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    if rest == "0" {
        return Ok(Some(std::time::Duration::ZERO));
    }
    if rest.is_empty() {
        return Err(invalid());
    }
    let mut total = 0.0_f64;
    let mut remaining = rest;
    while !remaining.is_empty() {
        let digits = remaining
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .ok_or_else(invalid)?;
        let amount: f64 = remaining[..digits].parse().map_err(|_| invalid())?;
        remaining = &remaining[digits..];
        let unit_end = remaining
            .find(|c: char| c.is_ascii_digit() || c == '.')
            .unwrap_or(remaining.len());
        let unit = match &remaining[..unit_end] {
            "ns" => 1e-9,
            "us" | "µs" | "μs" => 1e-6,
            "ms" => 1e-3,
            "s" => 1.0,
            "m" => 60.0,
            "h" => 3600.0,
            _ => return Err(invalid()),
        };
        total += amount * unit;
        remaining = &remaining[unit_end..];
    }
    if negative {
        return Ok(None);
    }
    std::time::Duration::try_from_secs_f64(total)
        .map(Some)
        .map_err(|_| invalid())
}

impl std::fmt::Display for KeepAlive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeepAlive::Seconds(seconds) => write!(f, "{seconds}"),
            KeepAlive::Duration(duration) => f.write_str(duration),
        }
    }
}

fn default_long_document_chunks() -> usize {
    20
}

fn default_enrich_model() -> String {
    "qwen3:4b-instruct".into()
}

pub(crate) fn default_embed() -> EmbedConfig {
    EmbedConfig {
        backend: EmbedBackend::default(),
        index_backend: IndexBackend::default(),
        model: default_embed_model(),
        dimensions: default_dimensions(),
        concurrency: default_concurrency(),
        batch: default_batch(),
        chunk_tokens: default_chunk_tokens(),
        prefix_scheme: None,
        ollama_url: default_ollama(),
        keep_alive: default_keep_alive(),
        start_ollama: default_start_ollama(),
        contextual: false,
        summarize_long_documents: false,
        long_document_chunks: default_long_document_chunks(),
        enrich_model: default_enrich_model(),
        remote: None,
        remote_error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::domain::config::Config;

    #[test]
    fn concurrency_for_cores_is_half_the_cores_clamped_one_to_four() {
        let cases = [(1, 1), (2, 1), (4, 2), (8, 4), (16, 4)];
        for (cores, expected) in cases {
            assert_eq!(
                concurrency_for_cores(cores),
                expected,
                "cores={cores} should give concurrency={expected}"
            );
        }
    }

    #[test]
    fn embed_backend_defaults_to_ollama_and_index_backend_to_auto() {
        let empty: Config = toml::from_str("").unwrap();
        for c in [Config::default(), empty] {
            assert_eq!(c.embed.backend, EmbedBackend::Ollama);
            assert_eq!(c.embed.index_backend, IndexBackend::Auto);
        }
    }

    #[test]
    fn embed_backend_reads_local_from_toml() {
        let c: Config =
            toml::from_str("[embed]\nbackend = \"local\"\nindex_backend = \"ollama\"\n").unwrap();
        assert_eq!(c.embed.backend, EmbedBackend::Local);
        assert_eq!(c.embed.index_backend, IndexBackend::Ollama);
    }

    #[test]
    fn keep_alive_durations() {
        use std::time::Duration;
        assert_eq!(
            KeepAlive::from("30m").as_duration(),
            Ok(Some(Duration::from_secs(1800)))
        );
        assert_eq!(
            KeepAlive::from("1h30m").as_duration(),
            Ok(Some(Duration::from_secs(5400)))
        );
        assert_eq!(
            KeepAlive::from("45s").as_duration(),
            Ok(Some(Duration::from_secs(45)))
        );
        assert_eq!(KeepAlive::from("0").as_duration(), Ok(Some(Duration::ZERO)));
        assert_eq!(
            KeepAlive::Seconds(0).as_duration(),
            Ok(Some(Duration::ZERO))
        );
        assert_eq!(
            KeepAlive::Seconds(90).as_duration(),
            Ok(Some(Duration::from_secs(90)))
        );
        assert_eq!(KeepAlive::Seconds(-1).as_duration(), Ok(None));
        assert_eq!(KeepAlive::from("-1m").as_duration(), Ok(None));
        for bad in ["soon", "", "30", "m", "1x"] {
            assert!(KeepAlive::from(bad).as_duration().is_err(), "{bad}");
        }
    }
}
