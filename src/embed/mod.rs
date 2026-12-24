pub mod autostart;
pub mod bulk;
pub mod calibrate;
pub mod choice;
pub mod local;
pub mod ollama;
pub use ollama::OllamaEmbedder;
pub mod openai;
pub mod probe;
pub mod source;
pub use openai::OpenAiEmbedder;

use anyhow::Result;

pub trait Embedder: Send + Sync {
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>>;
    fn embed_query(&self, text: &str) -> Result<Vec<f32>>;
    /// Issues a throwaway embed to pin the model resident in Ollama. Called by
    /// the `SessionStart` hook so the first real query doesn't pay the cold-load
    /// cost (Spike 2: ~2000ms cold vs ~24ms warm).
    fn warm(&self) -> Result<()>;
    /// Stamped into the index. A mismatch is a hard error, never a silent fallback.
    fn model_id(&self) -> String;
    fn dimensions(&self) -> usize;
}

impl<E: Embedder + ?Sized> Embedder for std::sync::Arc<E> {
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        (**self).embed_documents(texts)
    }
    fn embed_query(&self, text: &str) -> Result<Vec<f32>> {
        (**self).embed_query(text)
    }
    fn warm(&self) -> Result<()> {
        (**self).warm()
    }
    fn model_id(&self) -> String {
        (**self).model_id()
    }
    fn dimensions(&self) -> usize {
        (**self).dimensions()
    }
}

pub fn normalize(v: Vec<f32>) -> Vec<f32> {
    let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm == 0.0 {
        return v;
    }
    v.into_iter().map(|x| x / norm).collect()
}

/// Matryoshka truncation: taking a prefix of the vector and renormalizing is valid
/// for models trained with Matryoshka loss (Qwen3-Embedding is).
pub fn fit_dimensions(v: Vec<f32>, dims: usize) -> Vec<f32> {
    let mut v = v;
    if v.len() > dims {
        v.truncate(dims);
    } else if v.len() < dims {
        v.resize(dims, 0.0);
    }
    normalize(v)
}

pub(crate) fn decode_vectors(
    raw: Vec<Vec<f32>>,
    expected: usize,
    dims: usize,
) -> Result<Vec<Vec<f32>>> {
    anyhow::ensure!(
        raw.len() == expected,
        "the endpoint returned {} embeddings for {} inputs",
        raw.len(),
        expected
    );
    raw.into_iter()
        .enumerate()
        .map(|(i, floats)| {
            anyhow::ensure!(
                !floats.is_empty(),
                "embedding {i} decoded to no floats; refusing to index a placeholder"
            );
            anyhow::ensure!(
                floats.len() >= dims,
                "model returned {} dimensions but {} are configured; lower \
                 `dimensions` in config or choose another model",
                floats.len(),
                dims
            );
            Ok(fit_dimensions(floats, dims))
        })
        .collect()
}

pub fn any_cause(
    e: &anyhow::Error,
    matches: impl Fn(&(dyn std::error::Error + 'static)) -> bool,
) -> bool {
    e.chain().any(|c| {
        matches(c)
            || c.downcast_ref::<crate::embed::EmbedUnavailable>()
                .is_some_and(|inner| inner.0.chain().any(&matches))
    })
}

pub fn timed_out(e: &anyhow::Error) -> bool {
    any_cause(e, |c| {
        c.is::<local::LocalTimedOut>()
            || c.downcast_ref::<reqwest::Error>()
                .is_some_and(reqwest::Error::is_timeout)
    })
}

pub fn unreachable(e: &anyhow::Error) -> bool {
    any_cause(e, |c| {
        c.downcast_ref::<reqwest::Error>()
            .is_some_and(reqwest::Error::is_connect)
    })
}

#[derive(Debug)]
pub struct EndpointAnswered {
    pub status: reqwest::StatusCode,
    message: String,
}

impl EndpointAnswered {
    pub(crate) fn new(status: reqwest::StatusCode, message: String) -> Self {
        Self { status, message }
    }
}

impl std::fmt::Display for EndpointAnswered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EndpointAnswered {}

pub fn transient(e: &anyhow::Error) -> bool {
    if timed_out(e) {
        return false;
    }
    e.chain().any(|cause| {
        if let Some(http) = cause.downcast_ref::<reqwest::Error>() {
            return http.is_request();
        }
        cause
            .downcast_ref::<EndpointAnswered>()
            .is_some_and(|answered| matches!(answered.status.as_u16(), 429 | 502 | 503 | 504))
    })
}

pub const BULK_ATTEMPTS: u32 = 3;

pub(crate) fn retrying_transient<T>(endpoint: &str, call: impl FnMut() -> Result<T>) -> Result<T> {
    retry_transient_with(
        endpoint,
        BULK_ATTEMPTS,
        jittered_backoff,
        announce_on_stderr,
        call,
    )
}

fn announce_on_stderr(notice: &str) {
    use std::io::IsTerminal;
    let clear_progress_line = if std::io::stderr().is_terminal() {
        "\r\x1b[2K"
    } else {
        ""
    };
    eprintln!("{clear_progress_line}{notice}");
}

fn retry_transient_with<T>(
    endpoint: &str,
    attempts: u32,
    backoff: impl Fn(u32) -> std::time::Duration,
    mut notify: impl FnMut(&str),
    mut call: impl FnMut() -> Result<T>,
) -> Result<T> {
    let mut attempt = 1;
    loop {
        match call() {
            Err(e) if attempt < attempts && transient(&e) => {
                let wait = backoff(attempt);
                attempt += 1;
                notify(&format!(
                    "rhebok: embedding at {endpoint} failed ({e:#}); retrying in {:.1}s, \
                     attempt {attempt} of {attempts}",
                    wait.as_secs_f64()
                ));
                std::thread::sleep(wait);
            }
            outcome => return outcome,
        }
    }
}

fn jittered_backoff(failed_attempt: u32) -> std::time::Duration {
    use std::hash::{BuildHasher, Hasher};
    let ceiling_ms = 1000u64 << failed_attempt.saturating_sub(1).min(2);
    let noise = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    let fraction = 0.5 + 0.5 * (noise % 1000) as f64 / 1000.0;
    std::time::Duration::from_millis((ceiling_ms as f64 * fraction) as u64)
}

pub const CLI_READY_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

pub fn for_prompt_hook(cfg: &crate::config::EmbedConfig) -> Result<Box<dyn Embedder>> {
    let embedder = for_config(cfg)?;
    if cfg.backend == crate::config::EmbedBackend::Local {
        return Ok(Box::new(local::LocalEmbedder::new(cfg).failing_fast()));
    }
    Ok(embedder)
}

pub fn for_config(cfg: &crate::config::EmbedConfig) -> Result<Box<dyn Embedder>> {
    if let Some(e) = &cfg.remote_error {
        anyhow::bail!("{e}");
    }
    if cfg.backend == crate::config::EmbedBackend::Local {
        if let Some(refusal) = local_refusal(cfg) {
            anyhow::bail!("{refusal}");
        }
        return Ok(Box::new(local::LocalEmbedder::new(cfg)));
    }
    match &cfg.remote {
        Some(r) => Ok(Box::new(OpenAiEmbedder::new(cfg, r))),
        None => Ok(Box::new(OllamaEmbedder::new(cfg))),
    }
}

pub(crate) fn local_refusal(cfg: &crate::config::EmbedConfig) -> Option<&'static str> {
    if cfg.remote.is_some() {
        Some(LOCAL_REMOTE_CONFLICT)
    } else if !cfg!(feature = "local-embed") {
        Some(NO_LOCAL_EMBED_BUILD)
    } else if cfg.model != choice::GEMMA.model {
        Some(LOCAL_GEMMA_ONLY)
    } else if ollama::PrefixScheme::configured(cfg) != ollama::PrefixScheme::Gemma {
        Some(LOCAL_PREFIX_SCHEME)
    } else {
        None
    }
}

pub const LOCAL_GEMMA_ONLY: &str = "\"local\" runs EmbeddingGemma-2 only; set model = \"embeddinggemma-2:270m-bf16-text\" and re-index";
pub const LOCAL_REMOTE_CONFLICT: &str =
    "\"local\" and RHEBOK_EMBED_URL both choose the embedder; remove one";
pub const NO_LOCAL_EMBED_BUILD: &str = "this build of rhebok has no local embedding";
pub const LOCAL_PREFIX_SCHEME: &str = "\"local\" embeds with EmbeddingGemma-2's own prefixes; remove prefix_scheme or set it to \"gemma\"";

/// The embedding model could not be reached.
///
/// The one retrieval failure the dashboard reports as a 200 plus a banner
/// instead of a 503: Ollama being down is a stable runtime state the user can
/// see and fix, while a store error mid-query (a shadow swap landing between
/// two of this pipeline's queries) is transient and worth a retry. Without a
/// marker on the one call that talks to Ollama, `dashboard::search` had to
/// treat EVERY error from the pipeline as an embedding outage — and blamed
/// Ollama for store failures it had never asked Ollama about.
#[derive(Debug)]
pub struct EmbedUnavailable(pub anyhow::Error);

impl std::fmt::Display for EmbedUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "embedding model unavailable: {}", self.0)
    }
}

impl std::error::Error for EmbedUnavailable {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.0.chain().nth(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_mismatch_is_refused() {
        let err = decode_vectors(vec![vec![1.0, 0.0]], 2, 2)
            .unwrap_err()
            .to_string();
        assert!(err.contains("1 embeddings for 2 inputs"), "{err}");
    }

    #[test]
    fn an_empty_vector_is_refused() {
        let err = decode_vectors(vec![vec![]], 1, 2).unwrap_err().to_string();
        assert!(err.contains("refusing to index a placeholder"), "{err}");
    }

    #[test]
    fn a_narrow_vector_is_refused_naming_both_widths() {
        let err = decode_vectors(vec![vec![1.0, 0.0]], 1, 512)
            .unwrap_err()
            .to_string();
        assert!(err.contains("2 dimensions") && err.contains("512"), "{err}");
    }

    fn answered(status: u16) -> anyhow::Error {
        anyhow::Error::new(EndpointAnswered::new(
            reqwest::StatusCode::from_u16(status).unwrap(),
            format!("the endpoint answered {status}"),
        ))
    }

    #[test]
    fn only_overload_and_gateway_statuses_are_transient() {
        for status in [429, 502, 503, 504] {
            assert!(transient(&answered(status)), "{status}");
        }
        for status in [400, 401, 403, 404, 500, 501] {
            assert!(!transient(&answered(status)), "{status}");
        }
    }

    #[test]
    fn a_transient_status_is_found_under_added_context() {
        assert!(transient(&answered(503).context("while indexing")));
    }

    #[test]
    fn an_error_that_only_says_503_in_its_text_is_not_transient() {
        assert!(!transient(&anyhow::anyhow!(
            "the endpoint answered 503 Service Unavailable"
        )));
    }

    fn run_with(outcomes: Vec<Result<u32>>) -> (Result<u32>, usize, Vec<String>) {
        let mut outcomes = outcomes.into_iter();
        let mut calls = 0;
        let mut notices = Vec::new();
        let result = retry_transient_with(
            "http://host:1/api/embed",
            3,
            |_| std::time::Duration::ZERO,
            |n| notices.push(n.to_string()),
            || {
                calls += 1;
                outcomes.next().unwrap()
            },
        );
        (result, calls, notices)
    }

    #[test]
    fn a_transient_failure_is_retried_and_announced_with_endpoint_and_attempt() {
        let (result, calls, notices) = run_with(vec![Err(answered(503)), Ok(7)]);
        assert_eq!(result.unwrap(), 7);
        assert_eq!(calls, 2);
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert!(
            notices[0].contains("http://host:1/api/embed"),
            "{notices:?}"
        );
        assert!(notices[0].contains("attempt 2 of 3"), "{notices:?}");
        assert!(notices[0].contains("503"), "{notices:?}");
    }

    #[test]
    fn a_permanent_failure_is_returned_after_one_call() {
        let (result, calls, notices) = run_with(vec![Err(answered(404)), Ok(7)]);
        assert_eq!(result.unwrap_err().to_string(), "the endpoint answered 404");
        assert_eq!(calls, 1);
        assert!(notices.is_empty(), "{notices:?}");
    }

    #[test]
    fn the_last_attempt_returns_its_own_error_unchanged() {
        let (result, calls, notices) = run_with(vec![
            Err(answered(503)),
            Err(answered(502)),
            Err(answered(504)),
            Ok(7),
        ]);
        assert_eq!(result.unwrap_err().to_string(), "the endpoint answered 504");
        assert_eq!(calls, 3);
        assert_eq!(notices.len(), 2, "{notices:?}");
        assert!(notices[1].contains("attempt 3 of 3"), "{notices:?}");
    }

    #[test]
    fn the_backoff_starts_near_a_second_and_doubles() {
        for _ in 0..50 {
            let first = jittered_backoff(1).as_millis();
            let second = jittered_backoff(2).as_millis();
            assert!((500..=1000).contains(&first), "{first}");
            assert!((1000..=2000).contains(&second), "{second}");
            assert!(jittered_backoff(9).as_millis() <= 4000);
        }
    }

    #[test]
    fn a_good_batch_is_fitted_to_the_configured_width() {
        let out = decode_vectors(vec![vec![3.0, 4.0, 9.0]], 1, 2).unwrap();
        assert_eq!(out[0].len(), 2);
        let norm: f32 = out[0].iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-6, "must be renormalised: {norm}");
    }
}
