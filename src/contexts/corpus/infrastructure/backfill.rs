use crate::contexts::corpus::domain::index_stats::BackfillStats;
use crate::contexts::corpus::infrastructure::compact::republish_pack;
use crate::contexts::corpus::infrastructure::indexer::Indexer;
use crate::contexts::corpus::infrastructure::query_markers::yield_to_queries;
use crate::contexts::corpus::infrastructure::reindex::{another_index_is_running, embeds_locally};
use crate::contexts::embedding::{self, bulk, Embedder};
use crate::shared::domain::config::Config;
use crate::shared::infrastructure::index_lock::BackfillMarker;
use crate::shared::infrastructure::index_lock::IndexLock;
use crate::shared::infrastructure::pack;
use crate::shared::infrastructure::store::{IndexReader, IndexWriter};
use anyhow::{Context, Result};

/// How many chunks one embedding round trip handles, and so how often a
/// waiting prompt and the time budget are checked.
const BACKFILL_BATCH: usize = 64;

const BACKFILL_ROUND: usize = 1024;

/// Phase 2 of an asynchronous index: embeds the backlog `--no-embed` (or a
/// previous, interrupted `--backfill`) left behind, then republishes the pack
/// once every chunk has a vector.
///
/// Every round gets its OWN `IndexLock` acquire/release AND its own open/close
/// of the live `IndexWriter` — never one lock, and never one connection, held for
/// the whole run. Two different exclusions are at stake, and both need this:
/// `IndexLock` only keeps a second `rhebok index` from writing at the same
/// time, but it is LadybugDB's OWN file lock that actually blocks a reader
/// (the hook, `rhebok status`, `rhebok search`) from opening the database AT
/// ALL while any process holds it open (see `IndexReader::open`'s doc
/// comment on the shadow swap existing for exactly this reason). Releasing
/// `IndexLock` between rounds while holding one `IndexWriter` open across all of
/// them would leave the corpus just as unsearchable for the whole run as the
/// 86-minute synchronous embed this task exists to replace — dropping the
/// `IndexWriter` itself at the end of every round, not merely the pidfile, is what
/// actually gives a waiting reader its window.
///
/// The pending set is read fresh from the store on every round
/// (`IndexReader::chunks_without_vectors`) — never carried in memory across
/// rounds, and never across calls. A process killed mid-run leaves no
/// progress to lose, because none of it ever lived anywhere but the rows
/// already written back; the next call (or the next `SessionStart`) resumes
/// from exactly what the store holds, not from what this process remembers.
///
/// Runs until either the backlog is empty or `budget` elapses, whichever
/// comes first — a resumable slice, not an all-or-nothing transaction. Once
/// a call observes the backlog reach empty, it rebuilds and republishes the
/// pack via `republish_pack`, which copies the database into a shadow
/// unchanged and builds only the pack beside it: every chunk now has a stored
/// vector, so its `all_rows_for_pack` pass reads a pack with
/// `rows_with_vectors == rows`, and nothing in the database needs rewriting.
pub fn backfill_vectors(cfg: &Config, budget: std::time::Duration) -> Result<BackfillStats> {
    let live = Config::db_path();
    let (local_embedder, mut announcement) = if embeds_locally(cfg) {
        let bulk = bulk::for_bulk(cfg)?;
        let shared: std::sync::Arc<dyn Embedder> = std::sync::Arc::from(bulk.embedder);
        (Some(shared), Some(bulk.announcement))
    } else {
        (None, None)
    };
    let _running = BackfillMarker::claim(&live);
    let start = std::time::Instant::now();
    let mut stats = BackfillStats::default();
    let embedder_for_batch = || -> Result<Box<dyn Embedder>> {
        match &local_embedder {
            Some(shared) => Ok(Box::new(shared.clone())),
            None => embedding::for_config(&cfg.embed),
        }
    };

    loop {
        if start.elapsed() >= budget {
            break;
        }
        let pending = {
            let _lock = IndexLock::acquire(&live).ok_or_else(another_index_is_running)?;
            let store = IndexWriter::open(&live, cfg.embed.dimensions)?;
            let idx = Indexer::new(store, embedder_for_batch()?, cfg.clone());
            idx.check_model()?;
            idx.store().chunks_without_vectors(BACKFILL_ROUND)?
        };
        if pending.is_empty() {
            break;
        }
        if let Some(announcement) = announcement.take() {
            announcement.announce(&live);
        }
        let (mut ids, mut texts): (Vec<String>, Vec<String>) = pending.into_iter().unzip();

        let embedder = embedder_for_batch()?;
        let mut vecs = Vec::with_capacity(texts.len());
        for batch in texts.chunks(BACKFILL_BATCH) {
            if start.elapsed() >= budget {
                break;
            }
            // A prompt waiting on Ollama's single embedding slot takes priority —
            // the same mechanism the synchronous embed loop in
            // `index_documents_with` uses. See `yield_to_queries`.
            yield_to_queries(&live, std::time::Duration::from_secs(5));
            let embedded = embedder.embed_documents(batch)?;
            anyhow::ensure!(
                embedded.len() == batch.len(),
                "backfill: embedded {} vectors for {} chunks",
                embedded.len(),
                batch.len()
            );
            vecs.extend(embedded);
        }
        ids.truncate(vecs.len());
        texts.truncate(vecs.len());
        drop(embedder);
        if vecs.is_empty() {
            break;
        }
        let _lock = IndexLock::acquire(&live).ok_or_else(another_index_is_running)?;
        let store = IndexWriter::open(&live, cfg.embed.dimensions)?;
        let unchanged = store.still_pending(&ids)?;
        let embeddings: Vec<(String, Vec<f32>)> = ids
            .into_iter()
            .zip(texts)
            .zip(vecs)
            .filter(|((id, text), _)| unchanged.get(id) == Some(text))
            .map(|((id, _), vector)| (id, vector))
            .collect();
        store.set_chunk_embeddings(&embeddings)?;
        stats.embedded += embeddings.len();
        // `store` and `_lock` drop at the end of this iteration,
        // before the next one re-acquires either — see the doc comment above
        // on why dropping the `IndexWriter` itself, not just the lock, is required.
    }

    let store = IndexReader::open(&live, cfg.embed.dimensions)
        .context("backfill: could not reopen the live index to check the backlog")?;
    stats.remaining = store.count_chunks_without_vectors()? as usize;
    let vectored = (store.count_chunks()? as usize).saturating_sub(stats.remaining);
    drop(store);
    let pack_lacks_vectors = pack::manifest::Manifest::read(&live)
        .map_or(vectored > 0, |m| m.rows_with_vectors < vectored);

    if stats.remaining == 0 && (stats.embedded > 0 || pack_lacks_vectors) {
        // Every chunk now has a vector — rebuild and republish so `pack.vec`
        // appears.
        let _lock = IndexLock::acquire(&live).ok_or_else(another_index_is_running)?;
        republish_pack(cfg, &live)?;
        stats.republished = true;
    }

    Ok(stats)
}
