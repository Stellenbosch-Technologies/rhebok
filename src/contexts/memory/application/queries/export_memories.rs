use crate::contexts::memory::domain::memory::ExportRow;
use crate::contexts::memory::infrastructure::memory_reader::MemoryReader;
use anyhow::Result;

pub struct ExportMemoriesHandler<'a> {
    reader: &'a MemoryReader,
    dims: usize,
}

impl<'a> ExportMemoriesHandler<'a> {
    pub fn new(reader: &'a MemoryReader, dims: usize) -> Self {
        Self { reader, dims }
    }

    pub fn handle(&self) -> Result<Vec<ExportRow>> {
        self.reader.export_rows(self.dims)
    }
}
