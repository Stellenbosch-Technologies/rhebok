use crate::contexts::corpus::domain::index_run::{IndexPhase, IndexRun, OcrPass, RebuildMode};
use crate::contexts::corpus::domain::index_stats::IndexStats;
use crate::contexts::corpus::infrastructure::compact::compact_swap;
use crate::contexts::corpus::infrastructure::discover::{discover_counting, Deferral, Discovered};
use crate::contexts::corpus::infrastructure::document_summaries::{
    record_summary_outcome, reread_files_whose_summary_differs, summaries_failed_recently,
};
use crate::contexts::corpus::infrastructure::extraction_stamp::{
    entities_settled, extraction_stamp_path, save_extraction_stamp, ExtractionStamp,
};
use crate::contexts::corpus::infrastructure::indexer::Indexer;
use crate::contexts::corpus::infrastructure::progress::{clear_own_progress, RecognitionProgress};
use crate::contexts::corpus::infrastructure::publish::{
    doc_ids_of, prune_usage_to, row_chunk_ids, usage_for_pack,
};
use crate::contexts::corpus::infrastructure::query_markers::sweep_dead_query_markers;
use crate::contexts::corpus::infrastructure::scopes::{rescope_if_stale, write_scopes};
use crate::contexts::corpus::infrastructure::stamps::{load_stamps, save_stamps};
use crate::contexts::corpus::loaders::transcript;
use crate::contexts::corpus::usage;
use crate::contexts::embedding::{self, bulk, Embedder};
use crate::shared::domain::config::{self, Config};
use crate::shared::infrastructure::files::{copy_dir, publish_shadow};
use crate::shared::infrastructure::index_lock::IndexLock;
use crate::shared::infrastructure::index_paths::IndexPaths;
use crate::shared::infrastructure::store::IndexWriter;
use crate::shared::infrastructure::{pack, prehook_markers};
use anyhow::Result;

#[cfg(unix)]
pub fn lower_priority() {
    let who = 0 as libc::id_t;
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, who, 10);
    }
    if std::env::var_os("RHEBOK_REPORT_NICENESS").is_some() {
        let niceness = unsafe { libc::getpriority(libc::PRIO_PROCESS, who) };
        eprintln!("rhebok: niceness {niceness}");
    }
}

#[cfg(not(unix))]
pub fn lower_priority() {}

/// Builds a complete index in a sibling directory, then swaps it in with a
/// rename. Readers keep the old database open until the instant of the swap.
///
/// This exists because LadybugDB takes an exclusive OS file lock: a second
/// process cannot open the database at all while an indexer holds it. Indexing
/// in place therefore disables the prompt hook for the entire run, silently —
/// the hook still exits 0 and simply returns nothing. Measured: three probes
/// during an in-place reindex all returned 0 bytes.
///
/// `FromScratch` skips the seed copy, so the shadow is built from nothing and
/// every document is re-read and re-embedded. It deliberately does NOT delete
/// the live index first: doing that before the lock was taken destroyed the
/// directory a concurrent indexer was mid-swap on. Not seeding achieves the
/// same result and stays inside the lock, and the live index remains readable
/// for the whole rebuild.
///
/// `IndexRun::embedding(false)` is `--no-embed`: phase 1 of an asynchronous index. It is
/// ignored for `RebuildMode::Compact`, which never touches the embedder at
/// all regardless — there is nothing for it to skip.
///
/// `run.pass` is threaded into discovery and used to guard phase 2 itself — see
/// the `pass == OcrPass::Skip` check below, which is what stops phase 2 from
/// starting a phase 3.
pub fn reindex(cfg: &Config, run: IndexRun) -> Result<IndexStats> {
    let IndexRun {
        mode,
        embed,
        pass,
        ocr_queue,
    } = run;
    let live = Config::db_path();
    let local_bulk = if mode != RebuildMode::Compact && embed && embeds_locally(cfg) {
        Some(bulk::for_bulk(cfg)?)
    } else {
        None
    };

    // Before ANY filesystem mutation — see IndexLock's note on where the race is.
    // Held for the whole build-and-swap; released on drop, including error paths.
    let _lock = IndexLock::acquire(&live).ok_or_else(|| {
        anyhow::anyhow!("another `rhebok index` is already running; skipping this run")
    })?;
    clear_what_other_runs_left(&live);

    if mode == RebuildMode::Compact {
        // Compaction never touches the corpus, so none of the discovery /
        // stamp-fingerprint machinery below applies to it at all — it reads
        // the live store and nothing else. See `compact_swap`.
        return compact_swap(cfg, &live);
    }
    let embedder: Box<dyn Embedder> = match local_bulk {
        Some(bulk) => Box::new(bulk::AnnouncedOnFirstEmbed::new(
            bulk.embedder,
            bulk.announcement,
            &live,
        )),
        None => embedding::for_config(&cfg.embed)?,
    };
    let from_scratch = mode == RebuildMode::FromScratch;

    // Cheap pass first, before touching a single byte on disk.
    //
    // A run where nothing changed used to cost a 231MB directory copy and a
    // 157MB re-parse of the transcript corpus, every time — and `SessionStart`
    // fires one on every session. Statting the corpus against the previous
    // run's fingerprints costs a few hundred `stat` calls, and when it comes
    // back empty there is nothing to build and nothing to swap.
    // `--reindex` means "discard the existing index and rebuild from nothing".
    // Loading the real stamp map here would make `discover_stat_first` see
    // every document as unchanged (their mtimes/sizes have not moved), so
    // `probe.docs` would come back empty while the shadow starts genuinely
    // empty (seeding is skipped below for `from_scratch`) — publishing an
    // empty index over the real one. An empty stamp map makes every document
    // look new instead, so `from_scratch` actually re-reads the corpus.
    let stamps = if from_scratch {
        std::collections::HashMap::new()
    } else {
        let mut stamps = load_stamps(&live);
        if embed && matches!(pass, OcrPass::Skip) {
            reread_files_whose_summary_differs(cfg, &live, &mut stamps);
        }
        stamps
    };
    // And for the same reason, `from_scratch` must not DEFER either. The empty
    // stamp map above makes every live transcript look changed; deferring one
    // then means it is missing from a shadow that was built from nothing, so
    // "left for a later run" is really "deleted, and not back until the
    // session ends". `live_uris` cannot save it — `prune_missing` runs against
    // a store that never contained it. See `Deferral`.
    let defer = if from_scratch {
        Deferral::Forbidden
    } else {
        Deferral::Allowed
    };
    let recognition = (pass == OcrPass::Run)
        .then(|| RecognitionProgress::start(IndexPaths::of(&live).progress(), ocr_queue));
    let (probe, probe_stamps) = discover_counting(
        cfg,
        &stamps,
        defer,
        pass,
        &transcript::SessionRoots::from_env(),
        recognition.as_ref(),
    )?;
    // Kept across the publish below: the second pass runs only if this one
    // left work, and only after the index this run built is already live.
    let ocr_backlog = probe.ocr_pending.len();

    // The stamp map is a complete record of what was on disk last run, so it
    // answers the deletion question too: if the new map has exactly the same
    // keys, nothing was added, changed OR removed. No database access needed,
    // which is the point — the pre-flight must not take the store's lock.
    let unchanged_corpus = !stamps.is_empty()
        && probe.docs.is_empty()
        && probe_stamps.len() == stamps.len()
        && probe_stamps.keys().all(|k| stamps.contains_key(k));

    // The pack is a separate artifact from the database and from the stamp
    // file: an upgrade can land on a machine whose corpus has not changed
    // (so the fast path above looks free) but whose live index predates the
    // pack ever being built. Taking the fast path there would leave `db.stamps`
    // populated forever with no manifest on disk, and `Pack::open` refuses to
    // read without one — so retrieval would return nothing, forever, with the
    // hook still exiting 0. One `exists()` call keeps the genuine no-op free.
    let pack_present = live.join(pack::manifest::MANIFEST_FILE).exists();

    // Deferred transcripts carry their PREVIOUS fingerprint forward (see
    // `consider`), so a run whose only change is a live session's own
    // transcript still lands on this fast path: the key sets match and
    // `probe.docs` is empty. That is the intended shape — the deferral is
    // supposed to make the common case free, not to force a full rebuild. The
    // count below has to include them or the summary under-reports.
    //
    // KNOWN GAP, and it is a reporting one. Persisting the skip record is a
    // `set_meta` write, which needs the store, which takes LadybugDB's
    // exclusive file lock — the very thing this fast path and `db.stamps`
    // exist to avoid taking on a no-op run (see `IndexPaths::stamps`'s note on what
    // reading stamps from `IndexMeta` cost). So on a run where a live
    // transcript is the ONLY change, `rhebok status` still shows the previous
    // run's skip list, not this one's.
    //
    // AND THAT RUN IS NOT THE EXCEPTION — in the steady state this deferral
    // was built for it is EVERY run, so the gap is PERMANENT, not occasional.
    // An earlier draft of this comment said "on a run where…", which reads as
    // rare. It is not: N live sessions with nothing else changing is exactly
    // the case the deferral targets, and then every run reaches this return,
    // no run ever has real work, and `rhebok status` reports `skipped: none`
    // for as long as that lasts while N transcripts are deferred. Reproduced.
    // The only surviving channel in that state is stderr — and therefore
    // `db.log`, where the `SessionStart` indexer's output goes — which carries
    // `rhebok: deferring …` on every such run;
    // `the_deferral_line_reaches_stderr_on_a_real_run` pins that, and it is
    // load-bearing precisely because it is the only channel left. `rhebok
    // status` catches up as soon as any run has real work to do. Closing the
    // gap properly means giving `status` a lock-free channel to read — a side
    // file like `db.progress` — not opening the store here.
    // A PDF that pass one could not read past its text layer never reaches
    // `probe.docs` and is NEW, so it has no previous stamp to omit — the key
    // sets above match and `unchanged_corpus` reads true even though the file
    // is sitting in `ocr_pending`, wholly unrecognised. Without this clause,
    // dropping a fully-scanned PDF into an otherwise-settled corpus takes this
    // fast path forever: not this run, not any later run, until some other
    // file changes and drags the corpus onto the slow path incidentally.
    // `SessionStart` firing an index on every session is exactly why a genuine
    // no-op must stay free, but a backlog is work outstanding, not a no-op —
    // only phase 2 below can clear it, so a nonzero backlog must always reach
    // that block.
    if !from_scratch
        && unchanged_corpus
        && pack_present
        && ocr_backlog == 0
        && entities_settled(cfg, &live)
    {
        if pack::manifest::Manifest::was_written_by_an_older_pack_builder(&live) {
            eprintln!(
                "rhebok: the pack was built by an older version; rebuilding it from the stored rows"
            );
            return compact_swap(cfg, &live);
        }
        if let Err(e) = rescope_if_stale(cfg, &live) {
            eprintln!(
                "rhebok: project scopes were not refreshed ({e:#}); run `rhebok project rescope`"
            );
        }
        return Ok(IndexStats {
            skipped: probe.unchanged.len() + probe.deferred.len(),
            ..Default::default()
        });
    }

    let shadow = IndexPaths::of(&live).shadow();
    let _ = std::fs::remove_dir_all(&shadow);

    // Seed from the live index so stored content hashes survive. Without this
    // every document looks new and every chunk is re-embedded on every run:
    // three consecutive runs over an unchanged 25-note corpus each reported
    // `25 added, 0 skipped` at ~10s instead of skipping all 25 in under a
    // second. `SessionStart` indexes every session, so that is permanent
    // overhead. The copy is negligible beside it — 4.3 MB in ~0.00s.
    if live.exists() && !from_scratch {
        copy_dir(&live, &shadow)?;
    }

    // Written only after the swap succeeds.
    let fresh_stamps = probe_stamps;
    let generation = build_generation(cfg, &live, &shadow, embedder, probe, run)?;

    let _ = std::fs::remove_file(extraction_stamp_path(&live));
    publish_shadow(&live, &shadow)?;
    save_stamps(&live, &fresh_stamps);
    save_extraction_stamp(&live, generation.extraction_stamp.as_ref());
    prune_usage_to(&live, &generation.indexed_docs);
    // Clear the progress file on the success path too. `publish(true)` already
    // removes it, but a failure between there and here would leave a stale
    // file claiming a run is still going.
    let _ = std::fs::remove_file(IndexPaths::of(&live).progress());

    // PHASE 2. The index is already published, so from here nothing this does
    // can lose the run — but `IndexLock` is a pidfile keyed by PID, not a
    // reentrant lock, so `_lock` above must be dropped EXPLICITLY here: it is
    // a plain local still in scope at this point, and `ocr_pass` below opens
    // its own `IndexLock` on the same path. Left implicit, that acquire reads
    // the pidfile THIS process just wrote, sees its own pid via `pid_is_alive`,
    // and refuses — phase 2 would fail every single time with "another
    // `rhebok index` is already running", never actually running. Verified by
    // acquiring the same path twice in one process: the second call returns
    // `None`.
    drop(_lock);
    if pass == OcrPass::Skip {
        recognize_what_is_left(cfg, &live, embed, ocr_backlog);
    }

    Ok(generation.stats)
}

fn clear_what_other_runs_left(live: &std::path::Path) {
    sweep_dead_query_markers(live);
    prehook_markers::sweep_stale_markers(live, prehook_markers::STALE_MARKER_AGE);

    match usage::fold(live) {
        Ok(0) => {}
        Ok(n) => eprintln!("rhebok: folded {n} usage records"),
        Err(e) => eprintln!("rhebok: could not fold usage records — {e:#}"),
    }
}

struct Generation {
    stats: IndexStats,
    indexed_docs: std::collections::HashSet<String>,
    extraction_stamp: Option<ExtractionStamp>,
}

/// `idx` drops when this returns, releasing the shadow database's file lock
/// before the rename. Renaming a directory whose lock is still held leaves the
/// swapped-in copy unopenable.
fn build_generation(
    cfg: &Config,
    live: &std::path::Path,
    shadow: &std::path::Path,
    embedder: Box<dyn Embedder>,
    found: Discovered,
    run: IndexRun,
) -> Result<Generation> {
    let store = IndexWriter::open(shadow, cfg.embed.dimensions)?;
    let idx = Indexer::new(store, embedder, cfg.clone())
        .with_progress(IndexPaths::of(live).progress())
        .pausing_summaries(summaries_failed_recently(live).is_some())
        .in_phase(match run.pass {
            OcrPass::Skip => IndexPhase::Index,
            OcrPass::Run => IndexPhase::OcrIndex,
        });
    // Reuse the probe: discovery already ran above and re-running it would
    // parse every changed file a second time.
    let uris = found.live_uris();
    let mut stats = idx.index_documents_with(&found.docs, run.embed)?;
    record_summary_outcome(live, idx.summary_outcome());
    // Files the stat pass skipped never reach `index_documents`, so it
    // cannot count them. Without this the summary reports "0 skipped" on a
    // run that skipped hundreds.
    stats.skipped += found.unchanged.len() + found.deferred.len();
    // Only the changed documents need their links rebuilt. Unchanged ones
    // still have theirs, and `resolve_links` resolves against the whole
    // store rather than the slice it is handed.
    idx.resolve_links(&found.docs)?;
    stats.deleted = idx.prune_missing_keeping(&uris, &found.unreadable)?;
    let extraction_stamp = idx.extraction_stamp()?;
    // Written after the swap succeeds, not here — a stamp map saved for an
    // index that never landed would make the next run skip real work.
    let skipped = found.skipped;
    // Persist rather than print. The `SessionStart` indexer's stderr goes to
    // a log file the user never opens; `rhebok status` is where they look.
    let _ = idx.store().set_meta(
        "skipped",
        &serde_json::to_string(&skipped).unwrap_or_default(),
    );
    let ocr_pending: Vec<&str> = found
        .ocr_pending
        .iter()
        .map(|uri| uri.strip_prefix("file://").unwrap_or(uri))
        .collect();
    let _ = idx.store().set_meta(
        "ocr_pending",
        &serde_json::to_string(&ocr_pending).unwrap_or_default(),
    );

    // Build the pack INTO the shadow directory, so the rename below
    // publishes the database and the pack as one generation. Built after
    // the swap instead, there would be a window where a reader sees a new
    // database and a stale pack — and the row ordinal is the only thing
    // tying vectors to records, so that reader gets correct scores on the
    // wrong documents, silently.
    //
    // A pack that fails to build must abort the swap. Publishing a database
    // with no pack would leave retrieval reading nothing while the index
    // looks healthy.
    let pack_rows = idx.store().all_rows_for_pack()?;
    let indexed_docs = doc_ids_of(&pack_rows);
    // Read AFTER `resolve_links` above, so the counts describe the edges
    // this generation actually publishes. They go into `pack.links` so
    // authority weighting can run without opening the database — see
    // `pack::links`.
    let inbound = idx.store().inbound_link_counts()?;
    // Same reasoning as `inbound` above: read after `resolve_links`, from
    // the generation this publish actually describes, and carried onto
    // the pack so the prompt path can rank by lifecycle without opening
    // the database — see `pack::status`.
    let lifecycles = idx.store().all_lifecycles(&inbound)?;
    let row_ids = row_chunk_ids(&pack_rows);
    pack::PackBuilder::new(shadow, &idx.embedder().model_id(), cfg.embed.dimensions)
        .rows(pack_rows)
        .inbound_links(inbound)
        .lifecycles(lifecycles)
        .usage(usage_for_pack(live))
        .build()?;
    pack::graph::write(shadow, &row_ids, &idx.store().graph_for_pack()?)?;
    write_scopes(shadow, idx.store(), cfg);

    Ok(Generation {
        stats,
        indexed_docs,
        extraction_stamp,
    })
}

/// Not a queue and not a worker — a second ordinary incremental pass. Phase
/// 1 withheld a current stamp from every PDF that still owed pages, so this
/// pass sees exactly those as changed and everything else as unchanged, and
/// reads exactly those with recognition on.
///
/// Guarded hard, because a second pass is not cheap: it pays another seed
/// copy, another stat walk, and another full pack build (which now includes
/// `all_lifecycles`). A corpus with no scanned pages must never reach it.
/// `pass == OcrPass::Skip` is what stops phase 2 from starting a phase 3.
fn recognize_what_is_left(cfg: &Config, live: &std::path::Path, embed: bool, ocr_backlog: usize) {
    if ocr_backlog == 0 || cfg.pdf.ocr == config::OcrMode::Off {
        return;
    }
    eprintln!("rhebok: {ocr_backlog} PDF(s) still need recognition; running the OCR pass");
    let finished = ocr_pass(cfg, embed, ocr_backlog);
    clear_own_progress(&IndexPaths::of(live).progress());
    match finished {
        // Phase 2's counts are NOT folded into `stats`, and must not be:
        // `stats` describes the generation this call published, and phase
        // 2 published a different one after it. But the caller prints
        // `stats` and nothing else, so without this line every document
        // recovered by recognition is invisible in the reported totals —
        // silent under-reporting on the one path this feature adds, in a
        // codebase whose house failure mode is silence. Stderr rather than
        // stdout because that is where the rest of phase 2's output goes,
        // and because the `SessionStart` indexer's stderr is what reaches
        // `db.log`.
        Ok(s) => eprintln!(
            "rhebok: OCR pass: {} added, {} updated, {} chunks ({} written, {} reused)",
            s.added, s.updated, s.chunks, s.chunks_written, s.chunks_reused
        ),
        // Never fatal. The index is live and correct without this; the
        // backlog survives in the stamp gap and the next run retries it.
        Err(e) => eprintln!("rhebok: OCR pass did not complete: {e}"),
    }
}

/// Recognize the PDFs phase 1 left, and republish.
///
/// Deliberately a plain call back into the incremental path rather than a
/// bespoke pipeline: the stamp gap has already narrowed the work to exactly
/// the pending files, so the ordinary pass IS the OCR pass. The only
/// difference is the policy handed to discovery.
///
/// `embed` is threaded through from the caller's own choice rather than
/// hardcoded — a user who ran `rhebok index --no-embed` deliberately deferred
/// embedding (Ollama may not even be running), and phase 2 must not embed
/// behind that choice just because recognition finished. It reuses whatever
/// `embed` `reindex` was already called with.
///
/// Runs with `IndexLock` free. If a second `rhebok index` has taken it, this
/// returns that error, the caller logs it, and the backlog survives untouched
/// in the stamp gap for the next run.
fn ocr_pass(cfg: &Config, embed: bool, queued: usize) -> Result<IndexStats> {
    reindex(
        cfg,
        IndexRun::incremental().embedding(embed).recognizing(queued),
    )
}

pub(crate) fn another_index_is_running() -> anyhow::Error {
    anyhow::anyhow!("another `rhebok index` is already running; skipping this run")
}

pub(crate) fn embeds_locally(cfg: &Config) -> bool {
    cfg.embed.backend == config::EmbedBackend::Local
}
