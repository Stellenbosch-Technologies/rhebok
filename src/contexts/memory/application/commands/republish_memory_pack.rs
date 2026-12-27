use crate::contexts::memory::infrastructure::memory_repository::MemoryRepository;
use anyhow::Result;

pub struct RepublishMemoryPackHandler<'a> {
    repository: &'a MemoryRepository,
    dims: usize,
}

impl<'a> RepublishMemoryPackHandler<'a> {
    pub fn new(repository: &'a MemoryRepository, dims: usize) -> Self {
        Self { repository, dims }
    }

    pub fn handle(&self) -> Result<bool> {
        self.repository
            .republish_a_pack_from_an_older_version(self.dims)
    }
}
