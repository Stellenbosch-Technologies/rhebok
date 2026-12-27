use crate::contexts::corpus::infrastructure::discover::discover;
use crate::contexts::corpus::infrastructure::indexer::open_live_index;
use crate::contexts::corpus::infrastructure::loaders::load_target;
use crate::contexts::embedding::bulk;
use crate::shared::domain::config::Config;
use crate::shared::infrastructure::index_lock::IndexLock;
use anyhow::Result;

pub struct AddedDocument {
    pub title: String,
    pub chunks: usize,
    pub ambiguous_titles: Vec<String>,
}

pub fn add_document(cfg: &Config, target: &str) -> Result<AddedDocument> {
    let doc = load_target(target, &cfg.pdf)?;
    // `add` writes straight into the live database, so it must hold
    // the SAME lock `reindex` takes. Without it, an add landing
    // after the swap copied live -> shadow was written to a database
    // about to be renamed away: the document vanished with no error.
    // `SessionStart` spawns an indexer every session, so that race is
    // routine, not theoretical.
    let bulk = bulk::for_bulk(cfg)?;
    let _lock = IndexLock::acquire(&Config::db_path())
        .ok_or_else(|| anyhow::anyhow!("`rhebok index` is running; try again once it finishes"))?;
    bulk.announcement.announce(&Config::db_path());
    let idx = open_live_index(cfg, bulk.embedder)?;
    let stats = idx.index_documents(std::slice::from_ref(&doc))?;

    // Resolve against the WHOLE corpus, not just this document.
    // `upsert_document` DETACH DELETEs the node, which drops INBOUND edges
    // too — so re-adding a note that other notes link TO severs their links.
    // Measured: A->B was 1, dropped to 0 after `rhebok add` of B, and only
    // returned after the next full index. Passing every document lets those
    // inbound links be rebuilt immediately.
    let all = discover(cfg).unwrap_or_default();
    let mut corpus = all;
    if !corpus.iter().any(|d| d.id == doc.id) {
        corpus.push(doc.clone());
    }
    idx.resolve_links(&corpus)?;
    Ok(AddedDocument {
        title: doc.title,
        chunks: stats.chunks,
        ambiguous_titles: idx.ambiguous_titles().unwrap_or_default(),
    })
}
