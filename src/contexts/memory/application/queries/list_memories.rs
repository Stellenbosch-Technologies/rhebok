use crate::contexts::memory::domain::memory::{Filter, Memory};
use crate::contexts::memory::infrastructure::memory_reader::MemoryReader;
use anyhow::Result;

pub struct ListMemoriesHandler<'a> {
    reader: &'a MemoryReader,
}

impl<'a> ListMemoriesHandler<'a> {
    pub fn new(reader: &'a MemoryReader) -> Self {
        Self { reader }
    }

    pub fn handle(&self, filter: &Filter) -> Result<Vec<Memory>> {
        self.reader.list(filter)
    }
}
