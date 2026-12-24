pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod audit;
#[cfg(feature = "backup")]
pub mod backup;
pub mod bench;
pub mod budget;
pub mod chunk;
pub mod config;
pub mod context;
pub mod contexts;
pub mod dashboard;
pub mod doctor;
pub mod embed;
pub mod enrich;
pub mod entities;
pub mod golden;
pub mod hook;
pub mod index;
pub mod loaders;
pub mod local;
pub mod mcp;
pub mod memory;
pub mod onnx;
pub mod prehook;
pub mod project;
pub mod restart;
pub mod retrieve;
pub mod setup;
pub mod shared;
pub mod status;
pub mod update;
pub mod usage;

use anyhow::Result;

pub fn related_for(cfg: &config::Config, uri: &str) -> Result<Vec<shared::domain::hit::Hit>> {
    let store = shared::infrastructure::store::IndexReader::open(
        &config::Config::db_path(),
        cfg.embed.dimensions,
    )?;
    let doc_id = shared::domain::model::Document::new_id(uri);
    store.expand(&[shared::domain::model::Chunk::id(&doc_id, 0)], 2, 10)
}

/// Re-index everything. This is what the MCP `rhebok_update_index` tool calls.
///
/// It delegates to `index::reindex_swap` rather than writing to the live
/// database directly. Writing directly skipped BOTH protections the CLI path
/// has: the `IndexLock` (so an MCP index racing the `SessionStart` indexer
/// could interleave filesystem mutations) and the shadow swap (so the hook,
/// a separate process, got nothing at all for the duration — LadybugDB holds
/// an exclusive OS file lock). Same entrypoint, same guarantees.
pub fn index_now(cfg: &config::Config) -> Result<index::IndexStats> {
    index::reindex_swap(cfg)
}
