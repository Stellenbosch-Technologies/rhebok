use crate::shared::domain::config::Config;
use crate::shared::domain::document_detail::DocumentDetail;
use crate::shared::domain::hit::Hit;
use crate::shared::domain::model::{Chunk, Document};
use crate::shared::infrastructure::store::IndexReader;
use anyhow::Result;

pub(crate) fn related_to(cfg: &Config, uri: &str) -> Result<Vec<Hit>> {
    let store = IndexReader::open(&Config::db_path(), cfg.embed.dimensions)?;
    let doc_id = Document::new_id(uri);
    store.expand(&[Chunk::id(&doc_id, 0)], 2, 10)
}

pub(crate) fn detail_of(cfg: &Config, id: &str) -> Result<Option<DocumentDetail>> {
    IndexReader::open(&Config::db_path(), cfg.embed.dimensions)?.document_detail(id)
}
