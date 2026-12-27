use super::import_memories::{Embedders, ImportMemories, ImportMemoriesHandler};
use crate::contexts::memory::infrastructure::memory_repository::MemoryRepository;
use crate::shared::domain::config::Config;
use anyhow::Result;
use std::path::PathBuf;

pub struct Rebuilt {
    pub memories: usize,
    pub unreadable_store: Option<PathBuf>,
}

pub struct RebuildMemoriesHandler<'a> {
    repository: &'a MemoryRepository,
    embedders: Embedders<'a>,
    cfg: &'a Config,
}

impl<'a> RebuildMemoriesHandler<'a> {
    pub fn new(
        repository: &'a MemoryRepository,
        embedders: Embedders<'a>,
        cfg: &'a Config,
    ) -> Self {
        Self {
            repository,
            embedders,
            cfg,
        }
    }

    pub fn handle(&self) -> Result<Rebuilt> {
        let dims = self.cfg.embed.dimensions;
        let refilled = self
            .repository
            .replace_with_a_refilled_store(dims, |rows, fresh| {
                let exported = rows.len();
                let (saved, skipped) = ImportMemoriesHandler::new(fresh, self.embedders, self.cfg)
                    .handle(ImportMemories { rows })?;
                if !fresh.reader().has_a_store() {
                    return Ok(saved);
                }
                anyhow::ensure!(
                    skipped == 0,
                    "rebuild refused: {skipped} of {exported} memories would be dropped (below \
                     [memory] min_confidence, or otherwise invalid); the live memory store is \
                     untouched. Lower min_confidence or fix the rejected memories, then run \
                     `rhebok memory rebuild` again."
                );
                let fresh_count = fresh.reader().count_documents(dims)?;
                anyhow::ensure!(
                    fresh_count as usize == exported,
                    "rebuild refused: the fresh memory store holds {fresh_count} memories, not \
                     the {exported} that were exported; the live memory store is untouched."
                );
                Ok(saved)
            })?;
        Ok(Rebuilt {
            memories: refilled.outcome,
            unreadable_store: refilled.unreadable_store,
        })
    }
}
