use crate::contexts::corpus::{self, index_runs, IndexRun};
use crate::contexts::memory::{
    runs_automatically, DistillPending, MemoryRepository, RepublishMemoryPackHandler,
};
use crate::shared::domain::config::{self, Config};
use crate::shared::infrastructure::store::IndexReader;
use anyhow::Result;

#[derive(clap::Args)]
pub struct IndexArgs {
    /// Delete the existing index and rebuild from scratch
    #[arg(long, conflicts_with = "compact")]
    reindex: bool,
    /// Reclaim space lbug cannot: rebuild the index from its own rows,
    /// reusing every stored embedding. No re-embedding, no Ollama traffic.
    #[arg(long)]
    compact: bool,
    /// Publish immediately with no embeddings at all: BM25 keyword
    /// search works the moment this returns, vector search stays empty
    /// until `--backfill` runs. Phase 1 of an asynchronous index.
    #[arg(long, conflicts_with_all = ["compact", "backfill"])]
    no_embed: bool,
    /// Embed the backlog `--no-embed` (or a previous, interrupted
    /// `--backfill`) left behind, then republish the pack. Runs in short
    /// `IndexLock` slices and yields to prompts between batches — never
    /// holds the store open for the whole run. Phase 2 of an
    /// asynchronous index.
    #[arg(long, conflicts_with_all = ["compact", "reindex", "no_embed"])]
    backfill: bool,
}

pub fn run(cfg: &Config, args: IndexArgs) -> Result<()> {
    let IndexArgs {
        reindex,
        compact,
        no_embed,
        backfill,
    } = args;
    let outcome = index(cfg, reindex, compact, no_embed, backfill);
    index_runs::record_own_outcome(&Config::db_path(), if outcome.is_ok() { 0 } else { 1 });
    outcome?;
    Ok(())
}

fn goes_keyword_first(cfg: &Config) -> Result<bool> {
    use crate::contexts::embedding::bulk::{
        decide_before_the_model_is_needed, first_index, FirstIndex,
    };
    let index_exists = Config::db_path().exists();
    if index_exists {
        return Ok(false);
    }
    Ok(
        first_index(decide_before_the_model_is_needed(cfg)?, index_exists)
            == FirstIndex::KeywordFirst,
    )
}

fn print_no_embed_note() {
    println!(
        "note: published with no embeddings; run `rhebok index --backfill` \
         to fill them in"
    );
}

fn chunks(n: u64) -> String {
    if n == 1 {
        "1 chunk".to_string()
    } else {
        format!("{n} chunks")
    }
}

fn vectors_pending(cfg: &Config) -> Result<u64> {
    let db = Config::db_path();
    if !db.exists() {
        return Ok(0);
    }
    let store = IndexReader::open(&db, cfg.embed.dimensions)?;
    Ok(store.count_chunks_without_vectors()?.max(0) as u64)
}

fn embed_what_is_pending(cfg: &Config, keyword_first: bool) -> Result<()> {
    let pending = match vectors_pending(cfg) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("rhebok: could not count the chunks that have no vector \u{2014} {e:#}");
            return Ok(());
        }
    };
    if pending == 0 {
        return Ok(());
    }
    if keyword_first {
        eprintln!("rhebok: keyword search is ready; embedding the index now");
    } else {
        eprintln!(
            "rhebok: {} not yet embedded; embedding them now",
            chunks(pending)
        );
    }
    match corpus::backfill_vectors(cfg, std::time::Duration::MAX) {
        Ok(stats) => {
            print_backfill(&stats);
            Ok(())
        }
        Err(e) => {
            print_no_embed_note();
            let left = vectors_pending(cfg).unwrap_or(pending);
            Err(e.context(format!(
                "keyword search is live, with {} not yet embedded; run `rhebok index --backfill` to embed them",
                chunks(left)
            )))
        }
    }
}

fn print_backfill(stats: &corpus::BackfillStats) {
    println!(
        "backfilled: {} embedded, {} still pending{}",
        stats.embedded,
        stats.remaining,
        if stats.republished {
            " (pack republished)"
        } else {
            ""
        }
    );
}

fn republish_an_outdated_memory_pack(cfg: &Config) -> Result<bool> {
    if !cfg.memory.enabled {
        return Ok(false);
    }
    let repository = MemoryRepository::at_default_root();
    RepublishMemoryPackHandler::new(&repository, cfg.embed.dimensions).handle()
}

fn index(cfg: &Config, reindex: bool, compact: bool, no_embed: bool, backfill: bool) -> Result<()> {
    corpus::lower_priority();
    match republish_an_outdated_memory_pack(cfg) {
        Ok(true) => eprintln!("rhebok: rebuilt the memory pack, which an older version wrote"),
        Ok(false) => {}
        Err(e) => eprintln!("rhebok: the memory pack is outdated and was not rebuilt — {e:#}"),
    }
    if backfill {
        // Phase 2: drain whatever `--no-embed` (or a previous,
        // interrupted `--backfill`) left behind. Runs to completion —
        // an unbounded budget — because this is a direct, foreground
        // request; it still yields `IndexLock` and the store itself
        // between short batches the whole way, so it never blocks a
        // concurrent reader or writer for its own duration. See
        // `corpus::backfill_vectors`.
        print_backfill(&corpus::backfill_vectors(cfg, std::time::Duration::MAX)?);
        return Ok(());
    }

    // Builds into a shadow directory and swaps it in with a rename, so
    // the hook (a separate process) never sees the database mid-write.
    // LadybugDB takes an exclusive OS file lock, so indexing in place
    // would leave the hook returning nothing, silently, for the whole
    // run. See `corpus::reindex`.
    //
    // `--reindex` used to `remove_dir_all` the live database HERE,
    // before `reindex` took the writer lock — deleting the
    // directory out from under a concurrent indexer mid-swap. That is
    // the same race the lock exists to close, moved one line earlier.
    // It is now expressed as "do not seed the shadow from the live
    // index", which needs no wipe at all and happens under the lock.
    let run = if compact {
        IndexRun::compacting()
    } else if reindex {
        IndexRun::from_scratch()
    } else {
        IndexRun::incremental()
    };
    // `graph.kz` is what actually holds the space lbug cannot
    // reclaim, so the before/after line compaction reports is
    // measured against the whole store directory on disk, not any
    // in-memory estimate.
    let before_bytes = compact.then(|| corpus::dir_size(&Config::db_path()));
    let keyword_first = !no_embed && !compact && goes_keyword_first(cfg)?;
    let stats = corpus::run_index(cfg, run.embedding(!no_embed && !keyword_first))?;
    println!(
        "indexed: {} added, {} updated, {} skipped, {} removed, {} chunks \
         ({} written, {} reused, {} pruned)",
        stats.added,
        stats.updated,
        stats.skipped,
        stats.deleted,
        stats.chunks,
        stats.chunks_written,
        stats.chunks_reused,
        stats.chunks_pruned
    );
    if no_embed {
        print_no_embed_note();
    }
    if !no_embed && !compact && cfg.embed.backend == config::EmbedBackend::Local {
        embed_what_is_pending(cfg, keyword_first)?;
    }
    if let Some(before) = before_bytes {
        let after = corpus::dir_size(&Config::db_path());
        println!(
            "compacted: {:.1} MB -> {:.1} MB",
            before as f64 / 1_048_576.0,
            after as f64 / 1_048_576.0
        );
    }
    if runs_automatically(cfg) && !no_embed {
        let one_when_idle = DistillPending {
            limit: 1,
            require_idle: true,
        };
        match super::memory::distill_pending(cfg, one_when_idle) {
            Ok(r) if r.skipped_idle => eprintln!(
                "rhebok: distillation skipped — a prompt was seen in the last {}s",
                cfg.memory.distill_idle_secs
            ),
            Ok(r) if r.distilled > 0 => eprintln!(
                "rhebok: distilled {} session(s), {} pending",
                r.distilled,
                r.candidates - r.distilled
            ),
            Ok(_) => {}
            Err(e) => eprintln!("rhebok: distillation failed — {e:#}"),
        }
    }
    Ok(())
}
