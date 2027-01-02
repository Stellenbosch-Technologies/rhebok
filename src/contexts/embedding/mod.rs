mod domain;
mod infrastructure;

pub use domain::embedder::{EmbedUnavailable, Embedder};
pub(crate) use domain::vectors::decode_vectors;
pub use domain::vectors::{fit_dimensions, normalize};
pub use domain::{calibrate, choice, source};
pub use infrastructure::choose_backend::{
    for_config, for_prompt_hook, CLI_READY_LIMIT, LOCAL_GEMMA_ONLY, LOCAL_PREFIX_SCHEME,
    LOCAL_REMOTE_CONFLICT, NO_LOCAL_EMBED_BUILD,
};
pub(crate) use infrastructure::detached_process::spawn_detached;
pub(crate) use infrastructure::failures::retrying_transient;
pub use infrastructure::failures::{
    any_cause, timed_out, transient, unreachable, EndpointAnswered, BULK_ATTEMPTS,
};
pub use infrastructure::ollama::{self, OllamaEmbedder};
pub use infrastructure::openai::{self, OpenAiEmbedder};
pub use infrastructure::{autostart, bulk, chat, local, local_model, onnx, probe, reranker_server};
