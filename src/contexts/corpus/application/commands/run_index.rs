use crate::contexts::corpus::domain::index_run::IndexRun;
use crate::contexts::corpus::domain::index_stats::IndexStats;
use crate::contexts::corpus::infrastructure::reindex::reindex;
use crate::shared::domain::config::Config;
use anyhow::Result;

pub fn run_index(cfg: &Config, run: IndexRun) -> Result<IndexStats> {
    reindex(cfg, run)
}

/// Re-index everything. This is what the MCP `rhebok_update_index` tool calls.
///
/// It delegates to `run_index` rather than writing to the live
/// database directly. Writing directly skipped BOTH protections the CLI path
/// has: the `IndexLock` (so an MCP index racing the `SessionStart` indexer
/// could interleave filesystem mutations) and the shadow swap (so the hook,
/// a separate process, got nothing at all for the duration — LadybugDB holds
/// an exclusive OS file lock). Same entrypoint, same guarantees.
pub fn index_now(cfg: &Config) -> Result<IndexStats> {
    run_index(cfg, IndexRun::incremental())
}
