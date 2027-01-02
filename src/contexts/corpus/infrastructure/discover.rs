use crate::contexts::corpus::domain::index_run::OcrPass;
use crate::contexts::corpus::infrastructure::progress::RecognitionProgress;
use crate::contexts::corpus::infrastructure::query_markers::yield_to_queries;
use crate::contexts::corpus::infrastructure::stamps::stamp_for;
use crate::contexts::corpus::loaders::{self, transcript};
use crate::shared::domain::config::{self, Config};
use crate::shared::domain::model::Document;
use crate::shared::domain::session_agent::SessionAgent;
use crate::shared::domain::{ignore_list, pdf_error, skip};
use anyhow::{Context, Result};

/// What a discovery pass found, split by whether it had to be read.
///
/// A failing loader is skipped rather than aborting the run — one bad PDF must
/// not stop an index. Those skips are RETURNED, not just printed: `SessionStart`
/// spawns the indexer with stderr redirected, so a scanned PDF used to vanish
/// from search with no trace anywhere. `reindex` persists them for
/// `rhebok status` to report.
#[derive(Default)]
pub struct Discovered {
    /// New or changed. These were parsed and must be re-embedded.
    pub docs: Vec<Document>,
    /// Present and provably unchanged, so never opened. Still counted as live
    /// so pruning does not delete them.
    pub unchanged: Vec<String>,
    /// Changed on disk, and deliberately NOT read this run: a session
    /// transcript some live session is still appending to. See
    /// `TranscriptLoader::SETTLE`.
    ///
    /// Distinct from `unchanged`, which means "provably identical to what is
    /// already indexed". These are the opposite — known to differ, and left
    /// for a later run on purpose. Still live, so pruning does not delete
    /// them.
    pub deferred: Vec<String>,
    /// Reasons files were not indexed, for `rhebok status`.
    pub skipped: Vec<skip::Skip>,
    /// Files a `Config::ignore` entry excluded this run. Reported to the user
    /// because an exclusion nobody can see is indistinguishable from an empty
    /// directory, and this tool's failure mode is silence.
    pub ignored: usize,
    /// URIs of PDFs that still owe recognition after this pass.
    ///
    /// Normally empty in an `OcrPass::Run` pass: that pass either reads the
    /// pages or records the file as attempted, and the anti-retry rule in
    /// `consider_into` stamps the attempted failures so they are not tried
    /// forever. The exception is a file recognition never actually reached —
    /// `OCR_DISABLED` latched off partway through the run — which stays here
    /// precisely so `live_uris` keeps `prune_missing` off a document nothing
    /// looked at.
    ///
    /// Always empty when `[pdf] ocr = "off"`, in either pass: there is no
    /// second pass to hand the work to, so queueing would be a backlog that
    /// nothing can drain.
    pub ocr_pending: Vec<String>,
    /// Folders and transcript trees the walk could not list this run. Their
    /// indexed documents are out of reach of discovery, not deleted, so
    /// `prune_missing` keeps them.
    pub unreadable: Unreadable,
}

/// What a walk could not list. Documents under these are kept by pruning.
#[derive(Default)]
pub struct Unreadable {
    pub dirs: Vec<std::path::PathBuf>,
    pub transcripts: bool,
}

impl Unreadable {
    pub fn keeps(&self, uri: &str) -> bool {
        if SessionAgent::from_uri(uri).is_some() {
            return self.transcripts;
        }
        uri.strip_prefix("file://").is_some_and(|path| {
            let path = std::path::Path::new(path);
            self.dirs.iter().any(|dir| path.starts_with(dir))
        })
    }
}

fn walk_error_path(err: &ignore::Error) -> Option<&std::path::Path> {
    match err {
        ignore::Error::WithPath { path, .. } => Some(path),
        ignore::Error::WithDepth { err, .. } | ignore::Error::WithLineNumber { err, .. } => {
            walk_error_path(err)
        }
        _ => None,
    }
}

impl Discovered {
    fn note_unreadable(&mut self, root: &std::path::Path, err: ignore::Error) {
        let path = walk_error_path(&err).unwrap_or(root).to_path_buf();
        let io = std::io::Error::other(err.to_string());
        self.skipped.push(skip::Skip::unreadable(&path, &io));
        self.unreadable.dirs.push(path);
    }

    /// Every URI that exists on disk right now — the input `prune_missing`
    /// needs. Omitting `unchanged` here would delete the entire corpus.
    pub fn live_uris(&self) -> Vec<String> {
        let mut v: Vec<String> = self.docs.iter().map(|d| d.uri.clone()).collect();
        v.extend(self.unchanged.iter().cloned());
        // `deferred` belongs here for the same reason `unchanged` does, and
        // more urgently. `uri_is_discoverable` returns TRUE for every
        // `claude-session://` URI, so a transcript missing from this list is
        // deleted outright by `prune_missing` — and a deferred transcript is
        // normally already in the index from an earlier run. Leave it out and
        // every live session churns its own transcript out of the corpus and
        // back in again, which is worse than the re-chunking the deferral
        // exists to avoid.
        v.extend(self.deferred.iter().cloned());
        // `ocr_pending` belongs here for the same reason `deferred` does, and
        // the failure mode is identical in shape, not just in kind. A fully
        // scanned PDF already indexed from an earlier run yields
        // `Err(PdfError::Scanned)` when phase 1 loads it with OCR off, so it
        // never reaches `docs` — its `Err` arm only pushes to `ocr_pending`
        // and `skipped`. Leave it out of `live_uris` and `prune_missing`
        // deletes the very document this two-pass feature exists to keep:
        // the one that is entirely scanned images and has no text layer to
        // fall back on. A mixed PDF is unaffected, because its readable pages
        // still land in `docs`.
        v.extend(self.ocr_pending.iter().cloned());
        v
    }
}

/// One worker's share of a discovery walk.
///
/// `consider` used to capture `&mut found` and `&mut fresh` directly, which
/// made it an `FnMut` holding two unique borrows — neither `Sync` nor `Clone`,
/// so it could not be handed to a pool at all. Each worker fills its own
/// `Partial`; the main thread merges them after the join and sorts once.
#[derive(Default)]
struct Partial {
    found: Discovered,
    fresh: std::collections::HashMap<String, String>,
}

impl Partial {
    fn merge(&mut self, other: Partial) {
        self.found.docs.extend(other.found.docs);
        self.found.unchanged.extend(other.found.unchanged);
        self.found.deferred.extend(other.found.deferred);
        self.found.skipped.extend(other.found.skipped);
        self.found.ocr_pending.extend(other.found.ocr_pending);
        // A count, not a list: summed rather than concatenated.
        //
        // No worker ever sets it — `ignored` is counted on the WALK thread,
        // before the pool starts, and installed on the merged result
        // afterwards — so in practice both sides of this `+=` are zero. The
        // line is here to keep `merge` TOTAL: a field silently dropped by a
        // merge is the kind of thing that only shows up once something else
        // starts filling it in.
        self.found.ignored += other.found.ignored;
        self.fresh.extend(other.fresh);
    }
}

/// What kind of file a walk entry is, decided once so the pool does not
/// re-inspect extensions.
///
/// No `PartialEq`/`Eq`: nothing compares two `Kind`s, every use is a `match`.
/// `Settling` below is the one that IS compared, which is presumably where the
/// derives came from.
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Markdown,
    Pdf,
    Session(SessionAgent),
}

/// Whether a source is written incrementally by a still-running process, so a
/// file that changed moments ago is probably not finished changing.
///
/// Only transcripts are. A markdown note or a PDF arrives in one save from an
/// editor; there is no process appending to it, so waiting would only delay
/// the note the user just wrote.
///
/// A property of the SOURCE KIND. `Deferral` is the other half — a property of
/// the RUN — and a file is only ever left behind when both say so.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Settling {
    /// Read it as soon as it changes.
    No,
    /// Leave it for a later run while it is still being written.
    Wait,
}

/// Whether THIS RUN is allowed to leave a still-being-written transcript for a
/// later one.
///
/// Deferring is only ever safe when something else is still serving the file.
/// An incremental run seeds its shadow from the live index, so the version
/// read last time survives untouched and "later" really means later. A run
/// that builds from nothing has no such fallback: a file it does not read is
/// a file that is not in the index it publishes.
///
/// `rhebok index --reindex` was exactly that case and it lost data. `FromScratch`
/// passes an EMPTY stamp map (see `reindex`), so every transcript
/// looks changed, every live session's transcript is deferred, and the shadow
/// is published without them. `live_uris` keeping them out of `prune_missing`'s
/// way does not help — there is nothing to prune, because the rebuilt index
/// never had them. Reproduced end to end: 3 documents before, 2 after, and the
/// third did not come back for as long as its session kept appending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deferral {
    /// Leave it. The caller keeps what is already indexed, so a version one
    /// run out of date is still there to answer with.
    Allowed,
    /// Read it now, however fresh — the caller has no previous version to fall
    /// back on, so deferring can only lose the file.
    Forbidden,
}

/// Canonical, non-overlapping source roots.
///
/// `sources` is user-written and nothing ever deduplicated it. Two entries
/// where one contains the other — `["~/notes", "~/notes/work"]` — walk the
/// overlapping subtree TWICE, and both walks build the same canonical URI
/// because `consider` canonicalizes before formatting it. Two `Document`s then
/// share an id (`Document::new_id` hashes the URI) and race each other through
/// `upsert_document`'s `DETACH DELETE`.
///
/// This is what makes `found.docs.sort_by(|a, b| a.uri.cmp(&b.uri))` a TOTAL
/// order rather than a stable sort with an unpinned tie — the same class as the
/// five `chunk_id` tie-breaks CLAUDE.md lists.
///
/// Canonicalization happens AFTER the caller's existence check, never instead
/// of it: `canonicalize` fails on a missing path, and that check's message is
/// the one a user with a typo in `sources` should see.
///
/// REFUSES the run on a root it cannot canonicalize, rather than dropping it.
/// This used to be `filter_map(.. .ok())`, which is the same silent discard the
/// existence check above exists to prevent, reached through a different call:
/// a root that vanishes from the walk contributes zero documents, and
/// `prune_missing` then deletes every indexed document under it. `exists()`
/// passing while `canonicalize` fails is narrow — a directory whose search
/// permission was just removed, a symlink loop, an unmount racing the walk —
/// but the CONSEQUENCE is identical to a missing root, so the answer has to be
/// identical too. Reporting and continuing would leave the corpus-deleting half
/// of the behaviour intact and merely narrate it.
fn distinct_roots(sources: &[std::path::PathBuf]) -> Result<Vec<std::path::PathBuf>> {
    let mut canon: Vec<std::path::PathBuf> = Vec::with_capacity(sources.len());
    for p in sources {
        canon.push(p.canonicalize().with_context(|| {
            format!(
                "configured source `{}` exists but cannot be resolved. Check its \
                 permissions, or fix `sources` in {}. Refusing to index, because \
                 pruning against a partial scan would delete everything under \
                 this path.",
                p.display(),
                Config::config_path().display()
            )
        })?);
    }
    canon.sort();
    canon.dedup();

    // Sorted lexically, a containing root always precedes what it contains, so
    // one forward pass is enough.
    let mut kept: Vec<std::path::PathBuf> = Vec::new();
    for root in canon {
        if !kept.iter().any(|k| root.starts_with(k)) {
            kept.push(root);
        }
    }
    Ok(kept)
}

/// The `[pdf]` settings THIS pass loads with, which are not always the user's.
///
/// `Skip` forces `ocr = off` whatever was configured: that pass publishes the
/// text layer now and phase 2 recognizes afterwards. `Run` passes the user's
/// settings through untouched.
///
/// Free and pure so the forcing is testable without an OCR engine or a
/// scanned fixture — which matters more than it looks. A test that drives
/// `discover_stat_first_with` with `ocr = auto` can only OBSERVE the forcing on
/// a machine where those dylibs resolve: without them `Auto` falls back to the
/// text layer by itself, the results are identical, and every assertion passes
/// whether or not `Skip` did anything at all.
fn pdf_config_for(pass: OcrPass, cfg: &config::PdfConfig) -> config::PdfConfig {
    match pass {
        OcrPass::Skip => config::PdfConfig {
            ocr: config::OcrMode::Off,
            ..cfg.clone()
        },
        OcrPass::Run => cfg.clone(),
    }
}

/// One file, considered against the previous run's stamp.
///
/// Free rather than a closure so a pool can call it: the closure captured
/// `&mut found` and `&mut fresh`, which made it neither `Sync` nor `Clone`.
/// The accumulators are now the caller's, one per worker.
#[allow(clippy::too_many_arguments)]
fn consider_into(
    mine: &mut Partial,
    cfg: &Config,
    db: &std::path::Path,
    stamps: &std::collections::HashMap<String, String>,
    defer: Deferral,
    pass: OcrPass,
    path: &std::path::Path,
    kind: Kind,
    recognition: Option<&RecognitionProgress>,
) {
    use crate::contexts::corpus::loaders::{
        markdown::MarkdownLoader, pdf::PdfLoader, transcript::TranscriptLoader,
    };

    let (scheme, settling) = match kind {
        Kind::Markdown | Kind::Pdf => ("file://", Settling::No),
        Kind::Session(agent) => (agent.scheme(), Settling::Wait),
    };
    // A path that cannot be canonicalized is dropped here, and the drop has to
    // be VISIBLE. The URI is built FROM `canon`, so a file that fails this call
    // reaches none of `docs`, `unchanged`, `deferred` or `ocr_pending` — there
    // is no name to put in them. It used to reach `skipped` either, so the run
    // reported a corpus one document short with nothing anywhere saying which
    // one, which is the house failure mode exactly.
    //
    // It is not data LOSS today, but only by accident: `uri_is_discoverable`
    // canonicalizes each configured root the same way and fails the same way,
    // so `prune_missing` leaves an already-indexed copy of this document alone.
    // That symmetry is luck, not design — nothing states it and nothing tests
    // it — and it never told the user anything either way.
    let canon = match path.canonicalize() {
        Ok(canon) => canon,
        Err(e) => {
            // Both channels, in the loader-failure arm's own format: stderr
            // for the `db.log` the detached `SessionStart` indexer writes,
            // and the returned record for `rhebok status`.
            eprintln!("rhebok: skipping {}: {e}", path.display());
            mine.found.skipped.push(skip::Skip::unreadable(path, &e));
            return;
        }
    };
    let uri = format!("{scheme}{}", canon.display());
    let now = stamp_for(kind, path);
    if let (Some(now), Some(prev)) = (&now, stamps.get(&uri)) {
        if now == prev {
            mine.found.unchanged.push(uri.clone());
            mine.fresh.insert(uri, now.clone());
            return;
        }
    }
    // The file differs from what is indexed — but a transcript whose
    // session is still alive will differ again in a few seconds, so
    // reading it now buys a re-chunk of a file that is not finished.
    //
    // Nothing is lost, and the stamp map is the whole reason: what
    // gets recorded here is the PREVIOUS fingerprint — the version
    // actually in the index — never the current one. The next run
    // therefore still sees the file as changed and reads it. Recording
    // the current stamp instead would mark the file up to date without
    // ever having read it, and its new content would be unreachable
    // until some later write moved the mtime again. A transcript never
    // seen before records nothing at all, which says the same thing.
    //
    // "Nothing is lost" holds only because a later run has an index to
    // pick the file up INTO. `Deferral::Forbidden` is the caller saying
    // it does not — see `Deferral` — and it is the other half of this
    // condition rather than a refinement of it.
    if settling == Settling::Wait && defer == Deferral::Allowed {
        if let Some(age) = TranscriptLoader::settling_for(path) {
            mine.found.deferred.push(uri.clone());
            if let Some(prev) = stamps.get(&uri) {
                mine.fresh.insert(uri, prev.clone());
            }
            // Both channels, exactly like the loader-failure arm
            // below: stderr for the `db.log` that the detached
            // `SessionStart` indexer writes into, and the returned
            // record for `rhebok status`. A skip nobody can see is the
            // house failure mode.
            let why = format!(
                "still being written ({}s ago), waiting for {}s of quiet",
                age.as_secs(),
                TranscriptLoader::SETTLE.as_secs()
            );
            eprintln!("rhebok: deferring {}: {why}", path.display());
            mine.found.skipped.push(skip::Skip::settling(path, why));
            return;
        }
    }
    // THE POOL-WIDE QUERY GATE, and it is now every source type rather than
    // only PDFs.
    //
    // Positioned HERE, after both early returns above, rather than at the
    // top of the function or in the worker loop that calls it: the unchanged
    // fast path above never opens the file, and CLAUDE.md states "a no-op
    // run costs 0s" — gating before that path would make an unchanged file
    // pay a `read_dir` of the database directory and park on work that was
    // never going to happen. `SessionStart` fires an index every session, so
    // most files on most runs take that fast path. Putting the gate here
    // instead means it only ever blocks a document about to actually be
    // read.
    //
    // `yield_to_queries` does not compound: every worker polls the SAME
    // filesystem predicate and returns within one 100ms poll of the marker
    // going stale, which the embed pool in `indexer.rs` already demonstrates
    // with four workers. What used to break the contract was the LENGTH of a
    // unit — one uninterruptible OCR call of minutes, during which parking
    // meant nothing. Phase 1 no longer recognizes, so every unit here is a
    // parse and the workers park together at boundaries that arrive quickly.
    //
    // Phase 2 does recognize, and its OCR runs behind OCR_GATE one document
    // at a time, so it keeps the old single-threaded shape this contract was
    // written for.
    yield_to_queries(db, std::time::Duration::from_secs(5));
    let loaded = match kind {
        Kind::Markdown => MarkdownLoader::load_file(path).map(|doc| loaders::Loaded {
            doc,
            pending_ocr: Vec::new(),
            ocr_attempted: false,
        }),
        Kind::Session(agent) => agent.load_session(path).map(|doc| loaders::Loaded {
            doc,
            pending_ocr: Vec::new(),
            ocr_attempted: false,
        }),
        Kind::Pdf => PdfLoader::load_file_reporting(path, &pdf_config_for(pass, &cfg.pdf)),
    };
    if let (Kind::Pdf, Some(recognition)) = (kind, recognition) {
        recognition.recognized_one();
    }
    // Whether the USER wants recognition at all, which is a different question
    // from whether THIS pass performs it (`pass`).
    //
    // Every deferral below is conditional on this, because `reindex`
    // gates phase 2 on exactly the same expression. Withholding a stamp for a
    // pass that will never run leaves a backlog nothing can drain: a fully
    // scanned PDF keeps `ocr_backlog > 0` forever, which blocks the
    // unchanged-corpus fast path on EVERY run (a seed copy, a rebuild and a
    // full pack build on every `SessionStart`), and a mixed PDF is re-read and
    // re-chunked every run because it never receives a current stamp. `off`
    // promises the pre-OCR behaviour exactly: dropped pages are reported, the
    // document is stamped, and nothing is queued.
    let ocr_wanted = cfg.pdf.ocr != config::OcrMode::Off;
    match loaded {
        Ok(loaded) => {
            // A document that still owes recognition must NOT record a
            // current stamp: the stamp gap is the entire backlog
            // mechanism, and recording one here marks the file up to
            // date without ever having read those pages. Carrying the
            // PREVIOUS stamp forward is what `Settling::Wait` does for
            // a live transcript, for the same reason.
            //
            // In a `Run` pass the file has normally had its turn, so it is
            // stamped whatever is still pending — unless recognition was
            // never actually ATTEMPTED (the `OCR_DISABLED` latch tripped on an
            // earlier document), in which case this file has had no turn at
            // all and the gap must stay open.
            let owes_recognition = ocr_wanted
                && !loaded.pending_ocr.is_empty()
                && match pass {
                    OcrPass::Skip => true,
                    OcrPass::Run => !loaded.ocr_attempted,
                };
            if owes_recognition {
                mine.found.ocr_pending.push(uri.clone());
                if let Some(prev) = stamps.get(&uri) {
                    mine.fresh.insert(uri.clone(), prev.clone());
                }
            } else if let Some(n) = now {
                mine.fresh.insert(uri.clone(), n);
            }
            mine.found.docs.push(loaded.doc);
        }
        Err(e) => {
            // A fully scanned PDF has no good pages at all, so it
            // produces no document — but it is still a file the OCR
            // pass should try, and the stamp gap is how it gets
            // another turn.
            //
            // `Some(attempted)` is a scanned failure and carries whether
            // recognition was actually run; `None` is any other loader
            // failure, which is not this case at all.
            let scanned = match e.downcast_ref::<pdf_error::PdfError>() {
                Some(pdf_error::PdfError::Scanned { ocr_attempted, .. }) => Some(*ocr_attempted),
                _ => None,
            };
            // A `Run` pass re-queues a scanned PDF in exactly one case, and it
            // is the case with the data-loss consequence. `OCR_DISABLED` is
            // process-wide, so on a machine whose OCR engine cannot start the
            // FIRST scanned PDF trips the latch and every one after it is
            // never attempted — same `Err(Scanned)`, no recognition behind it.
            // Left out of `ocr_pending` those URIs vanish from `live_uris`,
            // and `prune_missing` DELETES the indexed copy; the anti-retry
            // stamp below then makes that deletion PERMANENT, recoverable only
            // by `--reindex`. Keeping the URI here is what holds the pruner
            // off, exactly as it does in phase 1.
            let requeue = ocr_wanted
                && match (scanned, pass) {
                    (Some(_), OcrPass::Skip) => true,
                    (Some(attempted), OcrPass::Run) => !attempted,
                    (None, _) => false,
                };
            if requeue {
                eprintln!("rhebok: queued for the OCR pass: {}", path.display());
                mine.found.ocr_pending.push(uri.clone());
                if let Some(prev) = stamps.get(&uri) {
                    mine.fresh.insert(uri, prev.clone());
                }
                return;
            } else if scanned == Some(true) && pass == OcrPass::Run {
                // THE ANTI-RETRY RULE, and the one place this
                // deliberately departs from the old behaviour — but
                // only for the ONE failure it exists for: a PDF that
                // was genuinely attempted with recognition enabled and
                // still yielded nothing (`PdfError::Scanned`, no
                // usable OCR engine, or a page that stays image-only
                // after OCR). A loader failure normally records no
                // stamp, so the file is reconsidered next run. With a
                // second pass that becomes an infinite retry for THIS
                // failure: a scanned PDF on a machine with no ONNX
                // Runtime would be attempted every session forever.
                // Recognition was genuinely attempted here, so the
                // file is marked seen and is retried when it CHANGES,
                // not on a loop. It is reported in `skipped` either
                // way.
                //
                // "Genuinely attempted" is now CHECKED (`Some(true)`)
                // rather than assumed from the pass. It used to be
                // assumed, and a latched-off run therefore stamped a
                // file recognition had never touched.
                //
                // Any OTHER failure in a `Run` pass — a locked file, a
                // partial write, an out-of-memory, a failed markdown
                // or transcript load — is NOT this case, and must
                // fall through to recording no stamp at all, exactly
                // like an ordinary incremental pass. Recording a
                // stamp for a transient failure would make the file
                // silently disappear from the index until its mtime
                // or size next changes.
                if let Some(n) = now {
                    mine.fresh.insert(uri.clone(), n);
                }
            }
            eprintln!("rhebok: skipping {}: {e:#}", path.display());
            mine.found.skipped.push(skip::Skip::from_error(path, &e));
        }
    }
}

/// Three-argument shim over `discover_stat_first_with`, fixed at `OcrPass::Skip`.
///
/// Exists because thirteen call sites in `tests/` use this shape, and because
/// `Skip` is the answer every caller but phase 2 wants — including `discover`,
/// below. See `discover_stat_first_with` for what `stamps`, `defer`, and `pass`
/// each mean.
pub fn discover_stat_first(
    cfg: &Config,
    stamps: &std::collections::HashMap<String, String>,
    defer: Deferral,
) -> Result<(Discovered, std::collections::HashMap<String, String>)> {
    discover_stat_first_with(cfg, stamps, defer, OcrPass::Skip)
}

/// Walk the configured sources, reading only what changed since last time.
///
/// `stamps` is the previous run's stat map, keyed by URI. A file whose mtime
/// and size both match is not opened at all.
///
/// `defer` is an argument rather than an inference from `stamps` because the
/// two states that must behave differently look identical from in here: a
/// first-ever index and a `--reindex` both arrive with an empty map. The first
/// may safely defer (nothing is lost — a later run picks the file up), the
/// second may not (it publishes over a live index that HAD the file). Only the
/// caller knows which it is, so only the caller may decide. See `Deferral`.
///
/// `pass` says whether THIS call may recognize scanned PDF pages. `Skip`
/// loads PDFs from the text layer only and records anything left unread in
/// `Discovered::ocr_pending`, carrying its PREVIOUS stamp forward so a later
/// `Run` pass sees it as still changed and reads it again. `Run` recognizes as
/// `[pdf] ocr` directs, and never populates `ocr_pending` by construction. See
/// `OcrPass`.
pub fn discover_stat_first_with(
    cfg: &Config,
    stamps: &std::collections::HashMap<String, String>,
    defer: Deferral,
    pass: OcrPass,
) -> Result<(Discovered, std::collections::HashMap<String, String>)> {
    let roots = transcript::SessionRoots::from_env();
    discover_stat_first_at(cfg, stamps, defer, pass, &roots)
}

pub fn discover_stat_first_at(
    cfg: &Config,
    stamps: &std::collections::HashMap<String, String>,
    defer: Deferral,
    pass: OcrPass,
    sessions: &transcript::SessionRoots,
) -> Result<(Discovered, std::collections::HashMap<String, String>)> {
    discover_counting(cfg, stamps, defer, pass, sessions, None)
}

pub fn discover_counting(
    cfg: &Config,
    stamps: &std::collections::HashMap<String, String>,
    defer: Deferral,
    pass: OcrPass,
    sessions: &transcript::SessionRoots,
    recognition: Option<&RecognitionProgress>,
) -> Result<(Discovered, std::collections::HashMap<String, String>)> {
    // Validate roots BEFORE walking. An unreadable root is a broken config or an
    // unmounted drive; walking it yields zero documents, and `prune_missing`
    // would then delete every document that lives under it. A root that exists
    // but is empty is a different thing — the user really did delete those
    // notes. Existence is the discriminator; emptiness is not.
    for root in &cfg.sources {
        anyhow::ensure!(
            root.exists(),
            "configured source `{}` does not exist. Fix `sources` in {}, or remove \
             the entry. Refusing to index, because pruning against a partial scan \
             would delete everything under this path.",
            root.display(),
            Config::config_path().display()
        );
    }

    let mut found = Discovered::default();
    // The seed the workers' partials merge INTO. Empty here and never written
    // between here and the merge — `HashMap::new()` rather than
    // `Default::default()` so that says itself, since a reader otherwise has to
    // scan forward to learn that nothing is being carried in.
    let fresh: std::collections::HashMap<String, String> = std::collections::HashMap::new();

    // Yielding is per DOCUMENT: `process_pdf_with_ocr` is one batch call, so a
    // single very large scanned PDF remains one uninterruptible unit.
    let db_for_yield = Config::db_path();

    // Walk first, load second. The walk is stat-bound and cheap; loading is
    // what costs. Collecting also turns the work into a plain slice, so the
    // pool below is the same shape as `index_documents_with`'s.
    let mut ignored = 0usize;
    let ignore = ignore_list::IgnoreList::new(&cfg.ignore);
    let mut work: Vec<(std::path::PathBuf, Kind)> = Vec::new();
    // Not `cfg.sources` — see `distinct_roots`. The existence check above
    // still runs against the raw list, so a broken entry still refuses; this
    // call refuses too, on the narrower failure `exists()` cannot see.
    let roots = distinct_roots(&cfg.sources)?;
    for root in &roots {
        for entry in ignore::WalkBuilder::new(root).build() {
            let entry = match entry {
                Ok(entry) => entry,
                Err(err) => {
                    found.note_unreadable(root, err);
                    continue;
                }
            };
            if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let p = entry.path();
            if ignore.matches(p) {
                ignored += 1;
                continue;
            }
            match p.extension().and_then(|e| e.to_str()) {
                // No yield here any more: the walk only stats, and the gate
                // moved onto the loading loop below where the cost actually is.
                Some("md") => work.push((p.to_path_buf(), Kind::Markdown)),
                Some("pdf") => work.push((p.to_path_buf(), Kind::Pdf)),
                _ => {}
            }
        }
    }
    let max_transcript_age = cfg
        .index_transcripts_max_age_days
        .map(|days| std::time::Duration::from_secs(u64::from(days) * 86_400));
    for (agent, transcripts) in sessions.enabled(cfg) {
        if !transcripts.exists() {
            continue;
        }
        for entry in ignore::WalkBuilder::new(transcripts).build() {
            let entry = match entry {
                Ok(entry) => entry,
                Err(err) => {
                    found.note_unreadable(transcripts, err);
                    found.unreadable.transcripts = true;
                    continue;
                }
            };
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            if ignore.matches(p) {
                ignored += 1;
                continue;
            }
            if let Some(max_age) = max_transcript_age {
                let age = std::fs::metadata(p)
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|m| m.elapsed().ok());
                if age.is_some_and(|age| age > max_age) {
                    continue;
                }
            }
            work.push((p.to_path_buf(), Kind::Session(agent)));
        }
    }

    // Printed, not silent. An exclusion nobody can see is indistinguishable
    // from an empty directory, and this tool's failure mode is silence.
    // `found.ignored` is set in here too, not on a line after: `found` starts
    // at 0, so nesting the assignment costs nothing when `ignored == 0`, and
    // it means this whole block cannot be deleted for looking like dead
    // reporting without also zeroing the count a test asserts on.
    if ignored > 0 {
        eprintln!(
            "rhebok: skipped {ignored} file(s) matching `ignore = {:?}`",
            cfg.ignore
        );
        found.ignored = ignored;
    }

    let workers = cfg.embed.concurrency.max(1).min(work.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = &work;
    let partials: Vec<Partial> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                let next = &next;
                let db_for_yield = &db_for_yield;
                scope.spawn(move || {
                    let mut mine = Partial::default();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some((path, kind)) = work.get(i) else {
                            break;
                        };
                        // The query gate now lives inside `consider_into`,
                        // after its unchanged-fast-path and settling-deferral
                        // returns — see the comment there for why.
                        consider_into(
                            &mut mine,
                            cfg,
                            db_for_yield,
                            stamps,
                            defer,
                            pass,
                            path,
                            *kind,
                            recognition,
                        );
                    }
                    mine
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| {
                // A panicked worker FAILS THE RUN. It must not degrade to a
                // partial corpus: `prune_missing` deletes what discovery did
                // not return, so silently losing one worker's share would
                // delete those documents from the index.
                h.join()
                    .map_err(|_| anyhow::anyhow!("a document loader panicked"))
            })
            .collect::<Result<Vec<_>>>()
    })?;

    let mut merged = Partial { found, fresh };
    for p in partials {
        merged.merge(p);
    }
    let mut found = merged.found;
    let fresh = merged.fresh;

    found.docs.sort_by(|a, b| a.uri.cmp(&b.uri));
    found.unchanged.sort();
    found.deferred.sort();
    // Sorted for the same reason as the three above: `skipped` is persisted
    // with `set_meta` and rendered by `rhebok status`, so walk order is
    // user-visible output. Parallel loading makes walk order nondeterministic.
    found.skipped.sort();
    found.ocr_pending.sort();
    Ok((found, fresh))
}

/// `discover_reporting`, discarding the skip record. For callers that only
/// need the documents.
///
/// `Deferral::Forbidden`, and that is not a detail. This enumerates the whole
/// corpus for a caller that is not publishing an index — `rhebok add` uses it so
/// `resolve_links` can resolve against every document rather than the one being
/// added. Deferring here would silently drop every transcript touched in the
/// last ten minutes, INCLUDING the session the user is typing the `rhebok add`
/// into, and the caller has no way to see that its corpus came back short.
pub fn discover(cfg: &Config) -> Result<Vec<Document>> {
    Ok(
        discover_stat_first(cfg, &Default::default(), Deferral::Forbidden)?
            .0
            .docs,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Partial::merge` is the ONLY route a worker's findings take to the
    /// caller, and it is a hand-written field-by-field copy — so a field added
    /// to `Discovered` and forgotten here is silently discarded by the pool,
    /// with nothing to show for it but a document that quietly never got
    /// indexed. `ocr_pending` was exactly such an addition.
    ///
    /// A unit test rather than an integration one because `Partial` is
    /// private, and widening its visibility to satisfy a test would be the
    /// worse trade. Every field of `other` is populated with a value distinct
    /// from `self`'s, so a merge that drops one, or copies the wrong one, is
    /// visible.
    #[test]
    fn merge_carries_every_field_of_a_workers_partial() {
        let mut into = Partial::default();
        into.found.docs.push(Document::new(
            crate::shared::domain::model::SourceType::Markdown,
            "file:///mine.md",
            "Mine",
            "body",
        ));
        into.found.unchanged.push("file:///mine-unchanged".into());
        into.found.deferred.push("file:///mine-deferred".into());
        into.found
            .skipped
            .push(crate::shared::domain::skip::Skip::settling(
                std::path::Path::new("mine"),
                "skipped".into(),
            ));
        into.found
            .ocr_pending
            .push("file:///mine-pending.pdf".into());
        into.found.ignored = 2;
        into.fresh.insert("file:///mine.md".into(), "1:1".into());

        let mut other = Partial::default();
        other.found.docs.push(Document::new(
            crate::shared::domain::model::SourceType::Pdf,
            "file:///theirs.pdf",
            "Theirs",
            "body",
        ));
        other
            .found
            .unchanged
            .push("file:///theirs-unchanged".into());
        other.found.deferred.push("file:///theirs-deferred".into());
        other
            .found
            .skipped
            .push(crate::shared::domain::skip::Skip::settling(
                std::path::Path::new("theirs"),
                "skipped".into(),
            ));
        other
            .found
            .ocr_pending
            .push("file:///theirs-pending.pdf".into());
        other.found.ignored = 3;
        other
            .fresh
            .insert("file:///theirs.pdf".into(), "2:2".into());

        into.merge(other);

        let uris: Vec<&str> = into.found.docs.iter().map(|d| d.uri.as_str()).collect();
        assert_eq!(uris, ["file:///mine.md", "file:///theirs.pdf"]);
        assert_eq!(
            into.found.unchanged,
            ["file:///mine-unchanged", "file:///theirs-unchanged"]
        );
        assert_eq!(
            into.found.deferred,
            ["file:///mine-deferred", "file:///theirs-deferred"]
        );
        assert_eq!(
            into.found
                .skipped
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>(),
            ["mine: skipped", "theirs: skipped"]
        );
        assert_eq!(
            into.found.ocr_pending,
            ["file:///mine-pending.pdf", "file:///theirs-pending.pdf"]
        );
        // Summed, not concatenated and not overwritten — 3 alone would be a
        // clobber and 2 alone a dropped field.
        assert_eq!(into.found.ignored, 5);
        assert_eq!(
            into.fresh.get("file:///theirs.pdf").map(String::as_str),
            Some("2:2"),
            "the worker's stamps must arrive too"
        );
        assert_eq!(
            into.fresh.get("file:///mine.md").map(String::as_str),
            Some("1:1"),
            "and must not displace the ones already here"
        );
    }

    /// A path `consider_into` cannot canonicalize must land in `skipped`.
    ///
    /// It used to `return` on `Err`, recording NOTHING — so the file reached
    /// none of `docs`, `unchanged`, `deferred`, `ocr_pending` or `skipped`, and
    /// `rhebok status` reported a corpus one document short with no line
    /// anywhere naming it. That it was not also DATA LOSS was luck:
    /// `uri_is_discoverable` canonicalizes the same path, fails the same way,
    /// and so keeps `prune_missing` off an already-indexed copy.
    ///
    /// A unit test rather than an integration one because reaching this arm
    /// through `discover_stat_first` needs the walk to hand over a path that
    /// then fails to canonicalize, and `ignore::WalkBuilder` does not follow
    /// symlinks, so a dangling link is filtered by `is_file()` before it ever
    /// gets here (`a_dangling_symlink_is_filtered_by_the_walk_before_the_loader_sees_it`
    /// in `tests/index.rs` pins that filtering, and says so). `consider_into`
    /// is private, so this is the level at which the arm is reachable at all.
    ///
    /// Mutation: restore `let Ok(canon) = path.canonicalize() else { return };`
    /// and this fails on the length assertion.
    #[test]
    fn a_canonicalize_failure_is_recorded_in_the_skip_list() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("no-such-note.md");
        let mut mine = Partial::default();

        consider_into(
            &mut mine,
            &Config::default(),
            dir.path(),
            &std::collections::HashMap::new(),
            Deferral::Forbidden,
            OcrPass::Skip,
            &missing,
            Kind::Markdown,
            None,
        );

        assert_eq!(
            mine.found.skipped.len(),
            1,
            "a path that cannot be canonicalized must be reported, not dropped"
        );
        assert!(
            mine.found.skipped[0]
                .to_string()
                .starts_with(&format!("{}: ", missing.display())),
            "the record must name the file, in the loader-failure arm's format: {:?}",
            mine.found.skipped[0]
        );
        // Nothing else may be claimed for a file that was never read.
        assert!(mine.found.docs.is_empty());
        assert!(mine.found.unchanged.is_empty());
        assert!(mine.found.deferred.is_empty());
        assert!(mine.found.ocr_pending.is_empty());
        assert!(mine.fresh.is_empty());
    }

    /// A source root that cannot be canonicalized must REFUSE the run.
    ///
    /// `filter_map(|p| p.canonicalize().ok())` dropped it instead, which is the
    /// same silent discard the existence check in `discover_stat_first_with`
    /// refuses loudly and for the same reason: a root missing from the walk
    /// contributes zero documents, and `prune_missing` deletes every indexed
    /// document under it.
    ///
    /// The fixture is a root that does NOT exist, because that is the only way
    /// to fail `canonicalize` without root privileges or an unmount — this
    /// function's caller checks existence first, so in production the failure
    /// arrives by the narrower routes named in `distinct_roots`' comment. What
    /// is under test is the arm, not the cause.
    ///
    /// Mutation: put the `filter_map` back (returning `Ok(kept)`) and the
    /// `is_err` assertion fails — the missing root is silently dropped and the
    /// good one comes back alone.
    #[test]
    fn a_source_root_that_cannot_be_canonicalized_refuses_the_run() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().to_path_buf();
        let bad = dir.path().join("unmounted-drive");

        let ok = distinct_roots(std::slice::from_ref(&good)).expect("a real root must resolve");
        assert_eq!(ok.len(), 1, "the control arm must still dedup to one root");

        let err = distinct_roots(&[good, bad.clone()])
            .expect_err("an unresolvable root must refuse the run, not vanish from it");
        let msg = format!("{err:#}");
        assert!(
            msg.contains(&bad.display().to_string()),
            "the refusal must name the offending root: {msg}"
        );
        assert!(
            msg.contains("Refusing to index"),
            "and must say why, like the existence check does: {msg}"
        );
    }

    /// The Skip pass loads PDFs with `ocr = off`, whatever the user configured.
    ///
    /// This is the half of that guarantee an integration test CANNOT pin on a
    /// machine without a working OCR engine: with `ocr = auto` and the
    /// engine unavailable, recognition falls back to the text layer by itself, so a
    /// Skip pass and a Run pass produce identical results and every assertion
    /// downstream passes whether or not `Skip` forced anything. Here the
    /// forcing is the only thing under test, and no dylib is involved.
    ///
    /// The `Run` arm is not decoration: without it a `_ => Off` would pass.
    ///
    /// Mutation: change the `Skip` arm to `cfg.clone()` and the first assertion
    /// fails; change `Run` to force `Off` and the second does.
    #[test]
    fn the_skip_pass_forces_ocr_off_and_the_run_pass_does_not() {
        use crate::shared::domain::config::{OcrMode, PdfConfig};
        let user = PdfConfig {
            ocr: OcrMode::Auto,
            ..PdfConfig::default()
        };

        assert_eq!(
            pdf_config_for(OcrPass::Skip, &user).ocr,
            OcrMode::Off,
            "phase 1 publishes the text layer; recognition is phase 2's job"
        );
        assert_eq!(
            pdf_config_for(OcrPass::Run, &user).ocr,
            OcrMode::Auto,
            "phase 2 must load with what the user actually asked for"
        );
        // Everything else is passed through, so the forcing cannot quietly
        // reset a DPI or a model directory alongside the mode.
        assert_eq!(pdf_config_for(OcrPass::Skip, &user).dpi, user.dpi);
    }
}
