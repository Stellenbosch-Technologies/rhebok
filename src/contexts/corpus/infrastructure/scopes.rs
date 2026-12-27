use crate::shared::domain::config::Config;
use crate::shared::infrastructure::index_lock::IndexLock;
use crate::shared::infrastructure::pack;
use crate::shared::infrastructure::project_scopes::scope_definitions;
use crate::shared::infrastructure::store::IndexReader;
use anyhow::{Context, Result};

/// Everything `compact_swap` needs from the live database, captured in one
/// pass so the `IndexReader` handle here goes out of scope before the shadow index
/// is built.
#[doc(hidden)]
pub fn rescope(cfg: &Config) -> Result<usize> {
    let live = Config::db_path();
    let _lock = IndexLock::acquire(&live).ok_or_else(|| {
        anyhow::anyhow!("an index is running; its publish rewrites the scopes, so wait for it")
    })?;
    rescope_at(cfg, &live)
}

pub(crate) fn rescope_if_stale(cfg: &Config, live: &std::path::Path) -> Result<()> {
    if !pack::scope::current(live, &scope_definitions(cfg)) {
        rescope_at(cfg, live)?;
    }
    Ok(())
}

fn rescope_at(cfg: &Config, live: &std::path::Path) -> Result<usize> {
    let defs = scope_definitions(cfg);
    let tags = IndexReader::open(live, cfg.embed.dimensions)
        .context("rescope: no index to scope — run `rhebok index` first")?
        .document_tags()?;
    pack::scope::write_beside(live, &tags, &defs)?;
    Ok(defs.len())
}

pub(crate) fn write_scopes(dir: &std::path::Path, store: &IndexReader, cfg: &Config) {
    let written = store
        .document_tags()
        .and_then(|tags| pack::scope::write_beside(dir, &tags, &scope_definitions(cfg)));
    if let Err(e) = written {
        eprintln!("rhebok: project scopes were not written ({e:#}); run `rhebok project rescope`");
    }
}
