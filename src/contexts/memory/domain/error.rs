#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryNotFound(pub String);

impl std::fmt::Display for MemoryNotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "no memory with id `{}`; run `rhebok memory list`",
            self.0
        )
    }
}

impl std::error::Error for MemoryNotFound {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryAmbiguous {
    pub id: String,
    pub matches: usize,
}

impl std::fmt::Display for MemoryAmbiguous {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "`{}` matches {} memories; give more of the id",
            self.id, self.matches
        )
    }
}

impl std::error::Error for MemoryAmbiguous {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryBusy;

impl std::fmt::Display for MemoryBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the memory store is busy (another rhebok process is writing memories); try again"
        )
    }
}

impl std::error::Error for MemoryBusy {}

#[derive(Debug, thiserror::Error)]
#[error(
    "the distillation model `{model}` is not in Ollama; run `ollama pull {model}`, or set \
     `distill_episodes = false` under `[memory]` to stop distilling sessions"
)]
pub struct DistillModelMissing {
    pub model: String,
}

#[derive(Debug, thiserror::Error)]
#[error(
    "{model} stopped at its {limit}-token limit before finishing a summary, so nothing was \
     saved; a model that reasons before it answers cannot fit, so set memory.distill_model to an \
     instruct model"
)]
pub struct SummaryCutOff {
    pub model: String,
    pub limit: u32,
}
