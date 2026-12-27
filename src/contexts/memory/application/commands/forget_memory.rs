use crate::contexts::memory::domain::confidence::DISABLED;
use crate::contexts::memory::domain::error::MemoryNotFound;
use crate::contexts::memory::domain::memory::{resolve_among, Filter, Memory};
use crate::contexts::memory::infrastructure::memory_repository::{
    Change, Decision, MemoryRepository,
};
use crate::shared::domain::config::Config;
use anyhow::Result;

pub struct ForgetMemory {
    pub id: String,
}

pub struct ForgetMemoryHandler<'a> {
    repository: &'a MemoryRepository,
    cfg: &'a Config,
}

impl<'a> ForgetMemoryHandler<'a> {
    pub fn new(repository: &'a MemoryRepository, cfg: &'a Config) -> Self {
        Self { repository, cfg }
    }

    pub fn handle(&self, forget: ForgetMemory) -> Result<Memory> {
        if !self.cfg.memory.enabled {
            anyhow::bail!(DISABLED);
        }
        let target = self
            .repository
            .read_again_under_the_lock_if_it_fails(|reader| {
                resolve_among(&reader.list(&Filter::default())?, &forget.id)
            })?;
        self.repository.write(self.cfg.embed.dimensions, |reader| {
            let current = reader
                .find(&target.doc_id)?
                .ok_or_else(|| MemoryNotFound(forget.id.trim().to_string()))?;
            Ok(Decision::Apply {
                changes: vec![Change::Delete {
                    doc_id: current.doc_id.clone(),
                }],
                outcome: current,
            })
        })
    }
}
