use crate::contexts::corpus::chunk::Chunker;
use crate::contexts::corpus::domain::index_run::IndexPhase;
use crate::contexts::corpus::domain::index_stats::IndexStats;
use crate::contexts::corpus::enrich::Enricher;
use crate::contexts::corpus::entities::{Extractor, Mention};
use crate::contexts::corpus::infrastructure::document_summaries::SummaryOutcome;
use crate::contexts::corpus::infrastructure::extraction_stamp::{
    extraction_stamp_path, ExtractionStamp, EXTRACTOR_STAMP,
};
use crate::contexts::corpus::infrastructure::progress::Progress;
use crate::contexts::corpus::infrastructure::query_markers::yield_to_queries;
use crate::contexts::embedding::{self, Embedder};
use crate::shared::domain::config::Config;
use crate::shared::domain::model::{self, Chunk, Document, SourceType};
use crate::shared::domain::session_agent::SessionAgent;
use crate::shared::infrastructure::store::{self, IndexWriter};
use anyhow::{bail, Result};

/// Index and query embeddings must come from the same model, so a mismatch
/// stops the run rather than silently producing an unsearchable index.
///
/// Also checks the on-disk schema version — extending this mechanism
/// rather than adding a second one. `embed_model` being unset is how a
/// brand-new store is told apart from an old one: a store that has never
/// been indexed has neither key set, and both get stamped together for
/// the first time. A store that already has `embed_model` set but no
/// `schema_version` is an OLD index written before schema versioning
/// existed — not a fresh store — so it is refused with the same remedy as
/// a model mismatch rather than silently adopting the new version, which
/// would leave stale rows (e.g. an old `embed_text` column an old binary
/// wrote) misread by code that now expects the new shape.
pub fn ensure_model_matches(store: &IndexWriter, mine: &str) -> Result<()> {
    let is_first_index = store.get_meta("embed_model")?.is_none();
    match store.get_meta("embed_model")? {
        None => store.set_meta("embed_model", mine)?,
        Some(stored) if stored == mine => {}
        Some(stored) => bail!(
            "index was built with embedding model `{stored}` but `{mine}` is configured; \
             run `rhebok index --reindex` to rebuild from scratch"
        ),
    }

    let my_schema = store::schema::SCHEMA_VERSION;
    match store.get_meta("schema_version")? {
        None if is_first_index => store.set_meta("schema_version", my_schema)?,
        None => bail!(
            "index predates schema version `{my_schema}` (chunks no longer store `fts_body`, \
             and lbug's FTS index is gone with it — the pack serves BM25 now); \
             run `rhebok index --reindex` to rebuild from scratch"
        ),
        Some(stored) if stored == my_schema => {}
        Some(stored) => bail!(
            "index schema is version `{stored}` but this binary needs `{my_schema}`; \
             run `rhebok index --reindex` to rebuild from scratch"
        ),
    }
    Ok(())
}

pub struct Indexer {
    /// Where a long run publishes progress for `rhebok status` to read.
    pub(super) progress_path: Option<std::path::PathBuf>,
    pub(super) progress_phase: IndexPhase,
    pub(super) store: IndexWriter,
    pub(super) embedder: Box<dyn Embedder>,
    pub(super) config: Config,
    pub(super) quiet: bool,
    pub(super) entities: Option<Extractor>,
    pub(super) live_db: Option<std::path::PathBuf>,
    pub(super) summaries: SummaryOutcome,
    pub(super) summaries_paused: bool,
}

const EXTRACTION_BATCH: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Extraction {
    Off,
    NewChunks,
    Deferred,
    Everything,
}

impl Indexer {
    pub fn new(store: IndexWriter, embedder: Box<dyn Embedder>, config: Config) -> Self {
        let entities = config
            .entities
            .enabled
            .then(|| Extractor::from_config(&config));
        Self {
            progress_path: None,
            progress_phase: IndexPhase::Index,
            store,
            embedder,
            config,
            quiet: false,
            entities,
            live_db: None,
            summaries: SummaryOutcome::default(),
            summaries_paused: false,
        }
    }

    pub fn pausing_summaries(mut self, paused: bool) -> Self {
        self.summaries_paused = paused;
        self
    }

    pub fn summary_outcome(&self) -> &SummaryOutcome {
        &self.summaries
    }

    pub fn writing_the_live_store(mut self, db: std::path::PathBuf) -> Self {
        self.live_db = Some(db);
        self
    }

    /// Publish progress to `path` while indexing. Set by `reindex`, which
    /// is the only path long enough for anyone to want to watch it.
    pub fn with_progress(mut self, path: std::path::PathBuf) -> Self {
        self.progress_path = Some(path);
        self
    }

    pub fn in_phase(mut self, phase: IndexPhase) -> Self {
        self.progress_phase = phase;
        self
    }

    pub fn silent(mut self) -> Self {
        self.quiet = true;
        self
    }

    pub fn store(&self) -> &IndexWriter {
        &self.store
    }

    pub fn embedder(&self) -> &dyn embedding::Embedder {
        self.embedder.as_ref()
    }

    pub(crate) fn check_model(&self) -> Result<()> {
        ensure_model_matches(&self.store, &self.embedder.model_id())
    }

    pub fn index_documents(&self, docs: &[Document]) -> Result<IndexStats> {
        self.index_documents_with(docs, true)
    }

    /// `index_documents`, with the option to skip the embedder entirely —
    /// phase 1 of an asynchronous index (`rhebok index --no-embed`). Every
    /// new or changed chunk is still chunked, still linked to its document,
    /// still written with the same `embed_hash` it would always get — only
    /// the `embedding` value itself is left NULL (see `IndexWriter::insert_chunks`'s
    /// empty-vector convention). `backfill_vectors` fills it in later.
    ///
    /// Contextual enrichment (`cfg.embed.contextual`) is skipped too when
    /// `embed` is false, not merely the embedding call — two reasons. First,
    /// phase 1 exists to publish with NO model round trip at all, and
    /// enrichment is its own model call. Second, and more importantly:
    /// `embed_text` itself is not stored on the `Chunk` row (only its hash
    /// is — see `schema.rs`), so `IndexReader::chunks_without_vectors` can only
    /// ever reconstruct the PLAIN form later (`Chunk::plain_embed_text`). If
    /// enrichment ran here, the `embed_hash` written now would be a hash of
    /// enriched text that no later reconstruction could ever reproduce —
    /// silently and permanently out of reach. Skipping enrichment here keeps
    /// the stored hash equal to the hash of exactly what `backfill_vectors`
    /// will actually embed.
    pub fn index_documents_with(&self, docs: &[Document], embed: bool) -> Result<IndexStats> {
        self.check_model()?;
        let extraction = self.extraction()?;

        let target = self.config.embed.chunk_tokens.max(64);
        let chunker = Chunker::new(target, target / 2);
        let enricher = Enricher::new(&self.config.embed);
        if self.summaries_paused {
            enricher.pause_summaries();
        }
        let mut stats = IndexStats::default();

        // Indexing embeds every chunk of every changed document, which is slow
        // on a first run — a 102MB transcript corpus is tens of minutes. Without
        // visible progress it is indistinguishable from a hang, and the previous
        // heartbeat counted documents, which says nothing when one document can
        // be a thousand times larger than another.
        let mut progress = Progress::new_at(docs, self.progress_path.clone(), self.quiet);
        progress.phase = self.progress_phase;

        // Chunking and embedding run on a pool; writes stay on this thread.
        //
        // Embedding is a network round-trip per batch of chunks, and the loop
        // used to do nothing else while it waited — on a 102MB transcript
        // corpus that is tens of minutes of an idle CPU. The store connection
        // is not shareable, so writes cannot be parallelised, but they are a
        // rounding error next to the embedding. Workers produce
        // (document, chunks, vectors); this thread consumes and writes.
        //
        // Hashes are fetched ONCE up front rather than per document: the skip
        // decision needs the store, and asking per document would have pulled
        // every worker back onto this thread for a lookup that is a single
        // query for the whole corpus.
        let known = self.store.all_doc_hashes()?;
        let summary_flags = self.store.summary_flags()?;
        let summary_cfg = &self.config.embed;
        let summaries_paused = self.summaries_paused;
        let needs_work = |doc: &Document| {
            let unchanged = known.get(&doc.id).is_some_and(|h| *h == doc.content_hash);
            let summary_differs = embed
                && summary_flags.get(&doc.id).is_some_and(|f| {
                    let wanted = model::wants_a_summary(summary_cfg, f.chunks);
                    f.summarized != wanted && !(wanted && summaries_paused)
                });
            !unchanged || summary_differs
        };
        let needs_work = &needs_work;
        // The database path, not a single marker path: markers are per-reader
        // now, so yielding means "is ANY reader's marker fresh?" — see
        // `query_marker_path`.
        let qdb = Config::db_path();
        let qdb = &qdb;

        // Existing embeddings for the documents about to be rebuilt, so an
        // append-only source pays only for what was appended. Fetched here,
        // once, because the store belongs to this thread and the pool below
        // cannot reach it. Only documents that actually changed are loaded —
        // for a growing transcript that is one document, and reusing its
        // chunks turns a full re-embed into a handful of new ones.
        //
        // Keyed by a hash of `embed_text`, not the text itself: the store
        // keeps only `embed_hash` (see Task 2 on `embed_text` -> `embed_hash`),
        // so this side of the join hashes its own candidate text to match.
        let mut reusable: std::collections::HashMap<String, Vec<f32>> = Default::default();
        for doc in docs.iter() {
            if !needs_work(doc) {
                continue;
            }
            if let Ok(existing) = self.store.embeddings_by_hash(&doc.id) {
                reusable.extend(existing);
            }
        }
        let reusable = &reusable;
        let workers = self.config.embed.concurrency.max(1).min(docs.len().max(1));
        let next = std::sync::atomic::AtomicUsize::new(0);

        type Built = (usize, Vec<Chunk>, Vec<Vec<f32>>, bool);
        // Bounded, so a fast pool cannot build an unbounded backlog of vectors
        // in memory while the writer catches up.
        let (tx, rx) = std::sync::mpsc::sync_channel::<Result<Built>>(workers * 2);
        let mut unsummarized = 0usize;
        let mut summarized_now = 0usize;

        std::thread::scope(|scope| -> Result<()> {
            for _ in 0..workers {
                let tx = tx.clone();
                let next = &next;
                let chunker = &chunker;
                let enricher = &enricher;
                let embedder = &self.embedder;
                scope.spawn(move || loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(doc) = docs.get(i) else { break };

                    if !needs_work(doc) {
                        if tx.send(Ok((i, Vec::new(), Vec::new(), false))).is_err() {
                            break;
                        }
                        continue;
                    }

                    let mut chunks = chunker.chunk(doc);
                    if chunks.is_empty() {
                        if tx.send(Ok((i, Vec::new(), Vec::new(), false))).is_err() {
                            break;
                        }
                        continue;
                    }
                    let mut summarized = false;
                    if embed {
                        match enricher.enrich(doc, &mut chunks) {
                            Ok(enriched) => summarized = enriched.summarized,
                            Err(e) => {
                                let _ = tx.send(Err(e));
                                break;
                            }
                        }
                    }
                    if !embed {
                        // Phase 1: no model round trip at all. Every chunk
                        // gets the empty-vector sentinel `insert_chunks`
                        // reads as "no embedding yet" — see its doc comment.
                        let vecs = vec![Vec::new(); chunks.len()];
                        if tx.send(Ok((i, chunks, vecs, false))).is_err() {
                            break;
                        }
                        continue;
                    }
                    // Embed only text we have no vector for. Identical text
                    // always yields an identical embedding from the same model,
                    // and `model_id` is stamped in the index and checked on
                    // open, so a reused vector can never come from another
                    // model. An append-only source therefore pays for what was
                    // appended instead of for the whole document.
                    //
                    // `reusable` is keyed by a hash of `embed_text`, not the
                    // text itself (the store keeps only `embed_hash`), so each
                    // chunk's hash is computed once up front and used for both
                    // the reuse lookup below and the fill-in loop after embedding.
                    let hashes: Vec<String> = chunks
                        .iter()
                        .map(|c| Document::content_hash(&c.embed_text))
                        .collect();
                    let need: Vec<String> = chunks
                        .iter()
                        .zip(&hashes)
                        .filter(|(_, h)| !reusable.contains_key(*h))
                        .map(|(c, _)| c.embed_text.clone())
                        .collect();
                    // A prompt is waiting on this same single-slot queue:
                    // let it through. See `query_marker_path`.
                    yield_to_queries(qdb, std::time::Duration::from_secs(5));
                    match embedder.embed_documents(&need) {
                        Ok(fresh) => {
                            // Rebuild in chunk order from the cache and the
                            // freshly embedded batch. A document can repeat the
                            // same text twice, so newly embedded vectors are
                            // memoised as we go.
                            let mut it = fresh.into_iter();
                            let mut seen: std::collections::HashMap<String, Vec<f32>> =
                                Default::default();
                            let mut vecs: Vec<Vec<f32>> = Vec::with_capacity(chunks.len());
                            for h in hashes.iter() {
                                if let Some(v) = reusable.get(h) {
                                    vecs.push(v.clone());
                                } else if let Some(v) = seen.get(h) {
                                    vecs.push(v.clone());
                                } else if let Some(v) = it.next() {
                                    seen.insert(h.clone(), v.clone());
                                    vecs.push(v);
                                } else {
                                    break;
                                }
                            }
                            if vecs.len() != chunks.len() {
                                let _ = tx.send(Err(anyhow::anyhow!(
                                    "embedding count mismatch: {} chunks, {} vectors",
                                    chunks.len(),
                                    vecs.len()
                                )));
                                break;
                            }
                            if tx.send(Ok((i, chunks, vecs, summarized))).is_err() {
                                break;
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Err(e));
                            break;
                        }
                    }
                });
            }
            // Dropped so the receiver ends once every worker has finished.
            drop(tx);

            let mut written_this_run = std::collections::HashSet::new();
            for msg in rx {
                let (i, chunks, vecs, summarized) = msg?;
                let flagged;
                let doc = if docs[i].source_type.can_carry_a_summary() {
                    flagged = docs[i].with_summary_flag(summarized);
                    &flagged
                } else {
                    &docs[i]
                };
                if embed
                    && !summarized
                    && doc.source_type.can_carry_a_summary()
                    && model::wants_a_summary(summary_cfg, chunks.len())
                {
                    unsummarized += 1;
                }
                if summarized {
                    summarized_now += 1;
                }

                if chunks.is_empty() {
                    // Either unchanged, or it produced no chunks at all. Both
                    // still upsert the Document node so a later run sees it as
                    // indexed rather than re-adding it forever; the unchanged
                    // case is distinguished by the hash we already looked up.
                    if !needs_work(doc) {
                        stats.skipped += 1;
                    } else {
                        if known.contains_key(&doc.id) {
                            stats.updated += 1;
                        } else {
                            stats.added += 1;
                        }
                        self.store
                            .in_transaction(|store| store.upsert_document(doc))?;
                    }
                    progress.advance(doc, 0);
                    continue;
                }

                if known.contains_key(&doc.id) {
                    stats.updated += 1;
                } else {
                    stats.added += 1;
                }

                debug_assert_eq!(chunks.len(), vecs.len());
                // upsert_document only replaces the Document node now;
                // replace_chunks decides which of this document's chunks
                // actually need rewriting, so an appended paragraph costs one
                // new chunk instead of the whole document.
                let first_write_of_a_new_document =
                    !known.contains_key(&doc.id) && written_this_run.insert(doc.id.clone());
                let (delta, extracted) = self.store.in_transaction(|store| {
                    store.upsert_document(doc)?;
                    let delta = if first_write_of_a_new_document {
                        store.insert_chunks_of_a_new_document(&doc.id, &chunks, &vecs)?
                    } else {
                        store.replace_chunks(&doc.id, &chunks, &vecs)?
                    };
                    let extracted = match extraction {
                        Extraction::NewChunks | Extraction::Deferred => {
                            self.mention_inserted(store, doc, &chunks, &delta.inserted_ids)?
                        }
                        Extraction::Off | Extraction::Everything => 0,
                    };
                    Ok((delta, extracted))
                })?;
                stats.chunks_extracted += extracted;
                stats.chunks += chunks.len();
                stats.chunks_written += delta.inserted;
                stats.chunks_reused += delta.kept;
                stats.chunks_pruned += delta.deleted;
                progress.advance(doc, chunks.len());
            }
            Ok(())
        })?;
        if unsummarized > 0 {
            eprintln!(
                "rhebok: {unsummarized} file(s) were indexed without a summary; a later \
                 `rhebok index` tries them again"
            );
        }
        self.summaries
            .record(enricher.summaries_failed(), summarized_now);
        if extraction == Extraction::Everything {
            stats.chunks_extracted += self.extract_everything(&mut progress)?;
        }
        self.record_extraction(&stats, extraction)?;
        progress.emit(true);
        progress.publish(true);

        Ok(stats)
    }

    fn extraction(&self) -> Result<Extraction> {
        let Some(extractor) = &self.entities else {
            return Ok(Extraction::Off);
        };
        let configured = extractor.configured_id();
        let reason = match self.store.get_meta(EXTRACTOR_STAMP)? {
            Some(stamp) if stamp == configured => None,
            Some(stamp) => Some(format!(
                "the entity extractor changed from `{stamp}` to `{configured}`"
            )),
            None => Some("no entity extractor is recorded for this index".to_string()),
        };
        if self.live_db.is_some() {
            if let Some(reason) = reason {
                self.say(&format!(
                    "{reason}; the next `rhebok index` extracts entities from every chunk"
                ));
                return Ok(Extraction::Deferred);
            }
            return Ok(Extraction::NewChunks);
        }
        if let Some(reason) = reason {
            self.say(&format!("{reason}, so every chunk is extracted once"));
            return Ok(Extraction::Everything);
        }
        Ok(Extraction::NewChunks)
    }

    fn say(&self, line: &str) {
        if !self.quiet {
            eprintln!("rhebok: {line}");
        }
    }

    fn mention_inserted(
        &self,
        store: &IndexWriter,
        doc: &Document,
        chunks: &[Chunk],
        inserted: &[String],
    ) -> Result<usize> {
        let Some(extractor) = &self.entities else {
            return Ok(0);
        };
        let inserted: std::collections::HashSet<&str> =
            inserted.iter().map(String::as_str).collect();
        let fresh: Vec<&Chunk> = chunks
            .iter()
            .filter(|c| inserted.contains(c.id.as_str()))
            .collect();
        for chunk in &fresh {
            mention_all(
                store,
                &chunk.id,
                &extractor.extract(&chunk.text, doc.source_type),
            )?;
        }
        Ok(fresh.len())
    }

    fn extract_everything(&self, progress: &mut Progress) -> Result<usize> {
        let Some(extractor) = &self.entities else {
            return Ok(0);
        };
        self.store
            .in_transaction(|store| store.clear_extracted_mentions())?;
        let rows = self.store.chunk_texts_for_extraction()?;
        progress.begin_extraction(rows.len());
        for batch in rows.chunks(EXTRACTION_BATCH) {
            let found: Vec<(&str, Vec<Mention>)> = batch
                .iter()
                .map(|(id, text, source)| {
                    let mentions = SourceType::parse(source)
                        .map(|source| extractor.extract(text, source))
                        .unwrap_or_default();
                    (id.as_str(), mentions)
                })
                .collect();
            self.store.in_transaction(|store| {
                found
                    .iter()
                    .try_for_each(|(id, mentions)| mention_all(store, id, mentions))
            })?;
            progress.advance_extraction(batch.len());
        }
        Ok(rows.len())
    }

    fn record_extraction(&self, stats: &IndexStats, extraction: Extraction) -> Result<()> {
        let before = self.extraction_stamp()?;
        match (&self.entities, extraction) {
            (_, Extraction::Deferred) => return Ok(()),
            (Some(extractor), _) => {
                self.store.in_transaction(|store| {
                    store.set_meta(EXTRACTOR_STAMP, &extractor.configured_id())
                })?;
            }
            (None, _) if stats.chunks_written > 0 => self
                .store
                .in_transaction(|store| store.delete_meta(EXTRACTOR_STAMP))?,
            (None, _) => {}
        }
        if let Some(db) = &self.live_db {
            if self.extraction_stamp()? != before {
                let _ = std::fs::remove_file(extraction_stamp_path(db));
            }
        }
        Ok(())
    }

    pub fn extraction_stamp(&self) -> Result<Option<ExtractionStamp>> {
        let Some(extractor) = self.store.get_meta(EXTRACTOR_STAMP)? else {
            return Ok(None);
        };
        Ok(Some(ExtractionStamp { extractor }))
    }

    /// Removes documents whose source URI is no longer present in `live_uris`.
    ///
    /// Refuses to empty a populated index. `discover` swallows loader errors and
    /// `Config::load` never fails — it returns defaults with `sources: []` — so an
    /// empty `live_uris` is indistinguishable from a typo'd source path, a moved
    /// directory, or an unmounted drive. Pruning on that signal would silently
    /// delete a corpus that took hours to build. Rebuilding is what
    /// `rhebok index --reindex` is for, and that is an explicit choice.
    /// True when `discover` is CAPABLE of enumerating this URI under the
    /// current config. Only such documents may be pruned.
    ///
    /// A document discovery cannot see is not "missing" — it is out of band.
    /// `rhebok add` writes two kinds of those: web clippings (an `https://` URI
    /// that lives nowhere on disk) and files from outside every configured
    /// root. Both used to be deleted by the very next `rhebok index`, which
    /// `SessionStart` spawns with stderr closed on every session — so anything
    /// you added was destroyed within minutes, with nothing printed anywhere.
    pub(crate) fn discoverable(&self, uri: &str) -> bool {
        uri_is_discoverable(&self.config, uri)
    }
}

/// Free-function form of `Indexer::discoverable`, so `reindex` can decide
/// whether anything needs pruning without building an `Indexer` first.
fn uri_is_discoverable(cfg: &Config, uri: &str) -> bool {
    // Transcripts are a managed source. When enabled, discovery enumerates all
    // of them, so absence really does mean deleted; when disabled, the user
    // asked for them gone and pruning is how that takes effect.
    if SessionAgent::from_uri(uri).is_some() {
        return true;
    }
    match uri.strip_prefix("file://") {
        Some(path) => {
            let path = std::path::Path::new(path);
            cfg.sources.iter().any(|root| {
                root.canonicalize()
                    .map(|root| path.starts_with(root))
                    .unwrap_or(false)
            })
        }
        // Web clippings, and anything else added out of band.
        None => false,
    }
}

fn mention_all(store: &IndexWriter, chunk_id: &str, mentions: &[Mention]) -> Result<()> {
    store.create_mentions_without_checking(
        chunk_id,
        mentions.iter().map(|m| (m.name.as_str(), m.kind)),
    )
}

pub(crate) fn open_live_index(cfg: &Config, embedder: Box<dyn Embedder>) -> Result<Indexer> {
    let live = Config::db_path();
    let store = IndexWriter::open(&live, cfg.embed.dimensions)?;
    Ok(Indexer::new(store, embedder, cfg.clone()).writing_the_live_store(live))
}
