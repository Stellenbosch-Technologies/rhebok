use crate::contexts::memory::domain::memory::Filter;
use crate::contexts::memory::infrastructure::memory_reader::MemoryReader;
use crate::shared::domain::memory_facts::MemoryKind;
use anyhow::Result;
use std::collections::HashMap;

pub struct CountMemoriesHandler<'a> {
    reader: &'a MemoryReader,
}

impl<'a> CountMemoriesHandler<'a> {
    pub fn new(reader: &'a MemoryReader) -> Self {
        Self { reader }
    }

    pub fn handle(&self) -> Result<HashMap<MemoryKind, usize>> {
        let mut out = HashMap::new();
        for m in self.reader.list(&Filter::default())? {
            *out.entry(m.facts.kind).or_insert(0) += 1;
        }
        Ok(out)
    }
}
