use crate::shared::infrastructure::store::query::DocumentRow;
use crate::shared::infrastructure::store::IndexReader;
use anyhow::Result;
use std::path::{Path, PathBuf};

pub fn uri_for(target: &str) -> String {
    if target.contains("://") {
        return target.to_string();
    }
    let path = std::fs::canonicalize(target).unwrap_or_else(|_| PathBuf::from(target));
    format!("file://{}", path.display())
}

pub(crate) fn indexed_document(db: &Path, dimensions: usize, uri: &str) -> Result<DocumentRow> {
    IndexReader::open(db, dimensions)?
        .all_document_rows()?
        .into_iter()
        .find(|d| d.uri == uri)
        .ok_or_else(|| anyhow::anyhow!("{uri} is not in the index"))
}
