use super::edit_memory::Rewrite;
use super::save_memory::SaveMemory;
use crate::contexts::embedding::Embedder;
use crate::contexts::memory::domain::memory::{Memory, Outcome};
use crate::contexts::memory::infrastructure::memory_repository::MemoryRepository;
use crate::shared::domain::config::Config;
use crate::shared::domain::memory_facts::MemoryFacts;
use anyhow::Result;

pub struct PromoteMemory {
    pub id: String,
}

pub struct PromoteMemoryHandler<'a> {
    repository: &'a MemoryRepository,
    embedder: &'a dyn Embedder,
    cfg: &'a Config,
}

impl<'a> PromoteMemoryHandler<'a> {
    pub fn new(
        repository: &'a MemoryRepository,
        embedder: &'a dyn Embedder,
        cfg: &'a Config,
    ) -> Self {
        Self {
            repository,
            embedder,
            cfg,
        }
    }

    pub fn handle(&self, promote: PromoteMemory) -> Result<Outcome> {
        Rewrite {
            repository: self.repository,
            embedder: self.embedder,
            cfg: self.cfg,
            old_id: &promote.id,
            replacement_for: made_global,
        }
        .run()
    }
}

fn made_global(target: &Memory) -> Result<SaveMemory, String> {
    if target.facts.project.is_none() {
        return Err(format!("{} is already global", target.id));
    }
    let MemoryFacts {
        kind,
        created,
        project: _,
        origin,
        confidence,
        session,
        source_hash,
        source_stamp,
    } = target.facts.clone();
    Ok(SaveMemory::builder(kind, target.text.clone(), origin)
        .title(target.title.clone())
        .confidence(confidence)
        .session(session)
        .source_hash(source_hash)
        .source_stamp(source_stamp)
        .created(created)
        .build())
}
