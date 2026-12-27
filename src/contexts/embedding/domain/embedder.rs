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
