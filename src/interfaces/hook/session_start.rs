use crate::contexts::{corpus, projects};
use crate::interfaces::hook::embedder_start::{start_the_embedder, start_the_reranker};
use crate::interfaces::hook::session_payload::{session_payload, STDIN_WAIT};
use crate::interfaces::hook::update_check::session_update_check;
use crate::shared::domain::config::Config;
use crate::shared::infrastructure::index_paths::IndexPaths;
use crate::shared::infrastructure::install_paths;
use crate::shared::infrastructure::log_file::open_log_for_append;
use std::io::Write;
use std::time::Duration;

/// How long a successful index buys before `SessionStart` will spawn another.
///
/// `SessionStart` fires on startup, on resume, on `/clear`, and on every
/// auto-compaction — in EVERY live Claude Code session, and this hook used to
/// spawn a detached `rhebok index` on all of them unconditionally. Measured on
/// this machine with seven sessions open: `db.log` held 247 completed runs and
/// 258 "another `rhebok index` is already running; skipping this run" refusals.
/// `IndexLock` was working — the runs were serialised, not concurrent — but
/// the moment one finished the next trigger started another, so the indexer
/// looked like it restarted on completion.
///
/// The signal is `corpus::last_index_age`, i.e. `db.stamps`' mtime, which is
/// written only after a successful swap. Two properties of that choice matter:
///
///   * It is a GLOBAL bound, not a per-session one. Every session reads the
///     same file beside the same database, so N concurrent sessions get at
///     most one run per interval BETWEEN them. That is what turns 247 runs a
///     day into at most ~96, and it is the half of this fix that scales with
///     the number of open sessions. The other half is
///     `TranscriptLoader::SETTLE`, which is what makes the runs that DO happen
///     cheap; this constant alone would not have been enough.
///   * A no-op run does not advance it, because the unchanged-corpus fast path
///     returns before `save_stamps`. The limit suppresses the runs that cost
///     something and leaves the free ones alone.
///
/// READ THE SECOND PROPERTY AS A LIMIT ON THE LIMIT, not only as a nicety. In
/// the steady state the deferral targets — N live sessions and nothing else
/// changing — every run is a no-op run, so `db.stamps`' mtime never moves and
/// this interval never actually binds. What bounds the cost there is that each
/// such run is a few hundred `stat` calls and returns before opening the store,
/// not that it was refused. Any argument of the form "the interval already
/// bounds X to four runs an hour" is therefore false in exactly the state that
/// matters most, and was made once in review.
///
/// Fifteen minutes. The floor is `TranscriptLoader::SETTLE` (ten): a shorter
/// interval spends whole runs re-discovering that every live session's
/// transcript is still too fresh to read, so the two numbers would fight. The
/// ceiling is patience — a note saved before a coffee break should be
/// searchable when you get back. Nothing here bounds a MANUAL `rhebok index`,
/// or the MCP `rhebok_update_index` tool, which is what a user reaches for when they
/// want it now.
const REINDEX_INTERVAL: Duration = Duration::from_secs(15 * 60);

/// What a `SessionStart` decided to do about indexing, and why.
#[derive(Debug, PartialEq, Eq)]
pub enum SessionStart {
    /// Spawn the detached indexer.
    Index,
    /// Do not. The string is the reason, written verbatim to `db.log`.
    Skip(String),
}

/// Decide whether a `SessionStart` should spawn an indexer.
///
/// Both inputs are arguments rather than read in here, so the decision can be
/// tested with no process, no database and no clock.
///
/// `source` is the payload's `source` field — `None` when stdin carried
/// nothing usable. `since_last_index` is `corpus::last_index_age`.
///
/// THE INTERVAL IS THE WHOLE DECISION. `source` reaches `db.log` and nothing
/// else: no trigger is refused for being the wrong KIND of trigger. That is
/// deliberate and it is the second version of this function — see the block
/// inside.
pub fn session_start_decision(
    source: Option<&str>,
    since_last_index: Option<Duration>,
) -> SessionStart {
    // NO SOURCE IS DENIED, INCLUDING `compact`, and this is the one place the
    // shipped behaviour changed after review.
    //
    // The first version refused `compact` outright, reasoning that a
    // compaction continues the same session so "nothing has changed on disk
    // that a startup or resume did not already cover". That claim is FALSE and
    // there is a repro: write a note mid-session, backdate `db.stamps` so the
    // interval is out of the picture, fire `source=compact` — the note is
    // never indexed, and no further trigger fires for the rest of that
    // session. The sentence confused the SESSION (a compaction does imply an
    // earlier startup) with the CLOCK (that startup may have been eight hours
    // and forty notes ago).
    //
    // Follow it through and it is this project's own house failure mode: in an
    // all-day single session, compaction is the ONLY trigger that fires, so
    // denying it means the index silently stops growing until the next
    // process. That is exactly the trade the `resume` and `clear` notes below
    // refuse to make, and it is worse than the storm of runs being fixed —
    // a storm is visible in `db.log`, a corpus that quietly stopped is not.
    //
    // What is given up is small and was measured on the wrong axis. Compaction
    // was "the single most frequent needless trigger", but frequency was never
    // the cost — the cost was that every run re-parsed 157MB of transcript.
    // With `TranscriptLoader::SETTLE` deferring live transcripts, a run over an
    // unchanged corpus is a few hundred `stat` calls and returns before it
    // opens the store at all. So a compaction now buys a sub-second no-op
    // process instead of a multi-minute one, and the interval below bounds the
    // runs that actually cost something for every source alike.
    //
    // `resume` cannot be denied by source: a resume can be days after the
    // session was left, and a user who always resumes would then never index
    // at all.
    //
    // `clear` cannot be denied either, for the same shape of reason. `/clear`
    // is user-initiated and marks the point at which the previous conversation
    // is FINISHED, which is exactly when its transcript becomes worth reading;
    // and for someone who works all day in one process it is the only boundary
    // that ever fires. Rate-limiting is what makes it cheap, not refusing it.
    //
    // An unknown or absent source indexes for the same reason: a trigger this
    // build has never heard of must not silently disable indexing.
    if let Some(age) = since_last_index {
        if age < REINDEX_INTERVAL {
            return SessionStart::Skip(format!(
                "source={} — last successful index finished {}s ago, inside the {}s interval",
                source.unwrap_or("unknown"),
                age.as_secs(),
                REINDEX_INTERVAL.as_secs()
            ));
        }
    }
    SessionStart::Index
}

/// Append one line to `db.log`.
///
/// Not stdout: `SessionStart` stdout is fed to the model as context, so a
/// diagnostic printed there would end up in the conversation. `db.log` is
/// where this hook's indexer subprocess already writes, so a decision line and
/// the run it did or did not produce sit next to each other.
pub(super) fn log_line(log: &std::path::Path, line: &str) {
    let stamped = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => format!("[{}] {line}\n", d.as_secs()),
        Err(_) => format!("[?] {line}\n"),
    };
    if let Ok(mut f) = open_log_for_append(log) {
        let _ = f.write_all(stamped.as_bytes());
    }
}

fn lessons_for(cfg: &Config, cwd: Option<&std::path::Path>) -> anyhow::Result<Option<String>> {
    use crate::contexts::memory::{MemoryReader, ShowLessonsHandler};
    if !cfg.memory.enabled {
        return Ok(None);
    }
    let filter = projects::MemoryFilter {
        cwd: cwd.map(std::path::Path::to_path_buf),
        project: cwd.and_then(|c| projects::resolve(cfg, c).project),
    };
    ShowLessonsHandler::new(&MemoryReader::at_default_root(), &cfg.memory).handle(&filter)
}

pub(super) fn run_session_start(cfg: &Config) {
    let paths = install_paths::Paths::from_env();
    let log_path = IndexPaths::of(&paths.db).log();

    // Warm the embedding model: Spike 2 measured 2000ms cold vs 24ms warm, and a
    // cold model would otherwise stall the first prompt of the session.
    // Unconditional, and deliberately above the indexing decision — warming is
    // what makes the FIRST PROMPT fast, which every session needs whether or
    // not this one is going to index.
    // SYNCHRONOUS, and it used to be a detached thread. That thread was never
    // joined, so `main` returned and the process tore down while the warm was
    // still inside reqwest and OpenSSL — and glibc caught the result on CI:
    //
    //   a_rate_limited_trigger_spawns_no_indexer_at_all        -> SIGSEGV (139)
    //   absent_empty_and_garbage_stdin_all_index_without_hanging -> SIGABRT (134)
    //     malloc_consolidate(): unaligned fastbin chunk detected
    //
    // Which tests failed is the evidence: both are the paths that return
    // FASTEST, so the process exits while the thread is still mid-flight. The
    // slower paths — the 500ms stdin wait, the enormous-stdin read — passed,
    // because by then the thread had finished. It never reproduced on macOS,
    // and no CI run reached these tests between 2026-08-26 and 2026-09-06.
    //
    // Waiting is affordable only because `warm` now uses the 4s `query_client`:
    // a refused connection returns at once, a cold model costs the ~2000ms
    // Spike 2 measured, and nothing can exceed 4s. Joining against the old 120s
    // client would have traded a crash for a two-minute stall in session
    // startup, which `SessionStart` treats as the worse failure of the two.
    start_the_embedder(cfg, &paths, &log_path);
    start_the_reranker(cfg, &paths.db, &log_path);

    let update_notice = session_update_check(cfg, &paths, &log_path);

    let db = Config::db_path();
    // Log, do not discard. This indexer runs on EVERY session and its output is
    // the only place skipped files, prune counts and model mismatches are
    // reported; sending it to /dev/null made every one of those failures
    // invisible. Appending to one file keeps startup silent without losing it.
    let log = IndexPaths::of(&db).log();

    // Deciding, rather than always indexing, is the fix for the restart loop —
    // see `REINDEX_INTERVAL`. The decision is recorded either way: a run that
    // silently did not happen is indistinguishable from one that happened and
    // found nothing, which is the failure mode this project keeps shipping.
    let payload = session_payload(STDIN_WAIT);
    let lessons = match lessons_for(cfg, payload.cwd.as_deref()) {
        Ok(block) => block,
        Err(err) => {
            log_line(
                &log,
                &format!("rhebok: lessons pack unreadable, lessons not injected — {err}"),
            );
            None
        }
    };
    if let Some(out) = session_start_stdout(update_notice, lessons) {
        print!("{out}");
    }
    let source = payload.source;
    match session_start_decision(source.as_deref(), corpus::last_index_age(&db)) {
        SessionStart::Skip(why) => {
            log_line(&log, &format!("rhebok: SessionStart did not index — {why}"));
            return;
        }
        SessionStart::Index => log_line(
            &log,
            &format!(
                "rhebok: SessionStart indexing — source={}",
                source.as_deref().unwrap_or("unknown")
            ),
        ),
    }

    // Detached so session startup is never blocked by indexing.
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(_) => return,
    };
    let sink = || {
        open_log_for_append(&log)
            .map(std::process::Stdio::from)
            .unwrap_or_else(|_| std::process::Stdio::null())
    };
    let _ = std::process::Command::new(exe)
        .arg("index")
        .stdout(sink())
        .stderr(sink())
        .spawn();
}

fn session_start_stdout(update_notice: Option<String>, lessons: Option<String>) -> Option<String> {
    match (update_notice, lessons) {
        (None, None) => None,
        (None, Some(block)) => Some(block),
        (Some(notice), Some(block)) => Some(format!("{notice}\n\n{block}")),
        (Some(notice), None) => {
            let out = serde_json::json!({
                "systemMessage": notice,
                "hookSpecificOutput": {
                    "hookEventName": "SessionStart",
                    "additionalContext": notice,
                }
            });
            Some(format!("{out}\n"))
        }
    }
}
