use crate::contexts::embedding::domain::choice::GEMMA;
use crate::contexts::embedding::domain::embedder::Embedder;
use crate::contexts::embedding::infrastructure::local::LocalEmbedder;
use crate::contexts::embedding::infrastructure::ollama::{OllamaEmbedder, PrefixScheme};
use crate::contexts::embedding::infrastructure::openai::OpenAiEmbedder;
use crate::shared::domain::config::{EmbedBackend, EmbedConfig};
use anyhow::Result;

pub const CLI_READY_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

pub fn for_prompt_hook(cfg: &EmbedConfig) -> Result<Box<dyn Embedder>> {
    let embedder = for_config(cfg)?;
    if cfg.backend == EmbedBackend::Local {
        return Ok(Box::new(LocalEmbedder::new(cfg).failing_fast()));
    }
    Ok(embedder)
}

pub fn for_config(cfg: &EmbedConfig) -> Result<Box<dyn Embedder>> {
    if let Some(e) = &cfg.remote_error {
        anyhow::bail!("{e}");
    }
    if cfg.backend == EmbedBackend::Local {
        if let Some(refusal) = local_refusal(cfg) {
            anyhow::bail!("{refusal}");
        }
        return Ok(Box::new(LocalEmbedder::new(cfg)));
    }
    match &cfg.remote {
        Some(r) => Ok(Box::new(OpenAiEmbedder::new(cfg, r))),
        None => Ok(Box::new(OllamaEmbedder::new(cfg))),
    }
}

pub(crate) fn local_refusal(cfg: &EmbedConfig) -> Option<&'static str> {
    if cfg.remote.is_some() {
        Some(LOCAL_REMOTE_CONFLICT)
    } else if !cfg!(feature = "local-embed") {
        Some(NO_LOCAL_EMBED_BUILD)
    } else if cfg.model != GEMMA.model {
        Some(LOCAL_GEMMA_ONLY)
    } else if PrefixScheme::configured(cfg) != PrefixScheme::Gemma {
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
