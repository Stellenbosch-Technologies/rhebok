use crate::budget::fit_to_budget;
use crate::config::Config;
use crate::store::Hit;
use std::io::{IsTerminal, Read, Write};
use std::time::Duration;

/// Words below which a prompt carries no retrievable intent. "yes", "continue",
/// and "now fix it" would otherwise inject noise on every turn.
const MIN_WORDS: usize = 4;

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
/// The signal is `index::last_index_age`, i.e. `db.stamps`' mtime, which is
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

/// How long to wait for Claude Code's `SessionStart` payload on stdin.
///
/// Claude Code writes the JSON and closes the pipe immediately, so this is
/// only ever reached when nothing is coming. It has to exist because
/// `read_to_string` on stdin blocks until EOF, and there are contexts where
/// EOF never arrives — most obviously
/// `$CLAUDE_PLUGIN_ROOT/bin/rhebok hook session-start` typed into a shell. A
/// hook that hangs until Claude Code's 60s timeout breaks session startup,
/// which is far worse than the indexing storm this decision exists to stop.
///
/// This is the guarantee, and it is the only one. A terminal is short-circuited
/// before the read even begins (see `read_stdin_bounded`), but that is a
/// latency optimisation layered on top — measured, the timeout alone answers a
/// real pty in 0.6s. What no terminal check could ever see is the case this
/// exists for: a pipe held open by a parent that never writes and never closes.
const STDIN_WAIT: Duration = Duration::from_millis(500);

pub fn should_retrieve(prompt: &str) -> bool {
    let p = prompt.trim();
    if p.is_empty() {
        return false;
    }
    p.split_whitespace().count() >= MIN_WORDS
}

pub fn build_context(hits: &[Hit], max_tokens: usize) -> Option<String> {
    if hits.is_empty() {
        return None;
    }
    let (body, _) = fit_to_budget(hits, max_tokens);

    if body.trim().is_empty() {
        return None;
    }
    Some(crate::budget::frame_context(&body))
}

/// Entry point for both hooks. Returns `()` and swallows every error: the
/// UserPromptSubmit hook must never be able to block the user's prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptAgent {
    ClaudeCode,
    Codex,
    Gemini,
}

impl PromptAgent {
    pub fn parse(id: &str) -> Option<PromptAgent> {
        match id {
            "claude-code" => Some(PromptAgent::ClaudeCode),
            "codex" => Some(PromptAgent::Codex),
            "gemini" => Some(PromptAgent::Gemini),
            _ => None,
        }
    }

    pub fn prompt_of(self, input: &str) -> Option<String> {
        serde_json::from_str::<serde_json::Value>(input)
            .ok()
            .map(|v| v["prompt"].as_str().unwrap_or_default().to_string())
    }

    pub fn envelope(self, context: Option<&str>) -> Option<String> {
        match (self, context) {
            (PromptAgent::ClaudeCode | PromptAgent::Codex, Some(ctx)) => Some(
                serde_json::json!({
                    "hookSpecificOutput": {
                        "hookEventName": "UserPromptSubmit",
                        "additionalContext": ctx,
                    }
                })
                .to_string(),
            ),
            (PromptAgent::ClaudeCode | PromptAgent::Codex, None) => None,
            (PromptAgent::Gemini, Some(ctx)) => Some(
                serde_json::json!({ "hookSpecificOutput": { "additionalContext": ctx } })
                    .to_string(),
            ),
            (PromptAgent::Gemini, None) => Some("{}".to_string()),
        }
    }
}

pub fn run(which: &str, cfg: &Config) {
    run_for(which, PromptAgent::ClaudeCode, cfg)
}

pub fn run_for(which: &str, agent: PromptAgent, cfg: &Config) {
    match which {
        "prompt" => run_prompt(cfg, agent),
        "mod-start" => run_mod_start(cfg),
        "session-start" => run_session_start(cfg),
        "load" => run_load(cfg),
        _ => {}
    }
}

fn run_load(cfg: &Config) {
    let started = std::time::Instant::now();
    let outcome =
        crate::embed::for_config(&cfg.embed).and_then(|e| e.embed_documents(&["warm".to_string()]));
    match outcome {
        Ok(_) => eprintln!(
            "rhebok: remote embedding model loaded in {:.1}s",
            started.elapsed().as_secs_f64()
        ),
        Err(e) => eprintln!("rhebok: loading the remote embedding model failed — {e:#}"),
    }
}

pub(crate) const REMOTE_LOAD_WINDOW: Duration = Duration::from_secs(120);

pub(crate) fn spawn_remote_load(log: &std::path::Path) -> std::io::Result<Option<u32>> {
    spawn_detached(log, "rload", &["hook", "load"], REMOTE_LOAD_WINDOW)
}

pub(crate) const EMBED_START_WINDOW: Duration = Duration::from_secs(30);

pub(crate) fn spawn_embed_server(log: &std::path::Path) -> std::io::Result<Option<u32>> {
    spawn_detached(log, "eload", &["embed-serve"], EMBED_START_WINDOW)
}

pub(crate) fn spawn_detached(
    log: &std::path::Path,
    marker_ext: &str,
    args: &[&str],
    window: Duration,
) -> std::io::Result<Option<u32>> {
    let marker = log.with_extension(marker_ext);
    let in_flight = std::fs::metadata(&marker)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < window);
    if in_flight {
        return Ok(None);
    }
    std::fs::write(&marker, std::process::id().to_string())?;
    let sink = || {
        open_log_for_append(log)
            .map(std::process::Stdio::from)
            .unwrap_or_else(|_| std::process::Stdio::null())
    };
    let exe = std::env::current_exe()?;
    let mut command = std::process::Command::new(exe);
    command
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(sink())
        .stderr(sink());
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let child = command.spawn()?;
    Ok(Some(child.id()))
}

fn run_prompt(cfg: &Config, agent: PromptAgent) {
    let context = prompt_context(cfg, agent);
    if let Some(out) = agent.envelope(context.as_deref()) {
        println!("{out}");
    }
}

fn run_mod_start(cfg: &Config) {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let session = session_id_of(&input);
    let injector = cfg.prehook.injector;
    let marked = injector == crate::prehook::Injector::Mod
        && session.as_deref().is_some_and(|s| {
            crate::prehook::mark_mod_running(&Config::db_path(), s).unwrap_or(false)
        });
    println!(
        "{}",
        serde_json::json!({ "injector": injector.as_str(), "marked": marked })
    );
}

fn session_id_of(input: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(input)
        .ok()
        .and_then(|v| v["session_id"].as_str().map(str::to_string))
}

fn prompt_context(cfg: &Config, agent: PromptAgent) -> Option<String> {
    let mut input = String::new();
    if std::io::stdin().read_to_string(&mut input).is_err() {
        return None;
    }
    if agent == PromptAgent::ClaudeCode
        && !crate::prehook::command_hook_injects(
            cfg.prehook.injector,
            &Config::db_path(),
            session_id_of(&input).as_deref(),
        )
    {
        return None;
    }
    let prompt = agent.prompt_of(&input)?;
    let cwd = serde_json::from_str::<serde_json::Value>(&input)
        .ok()
        .and_then(|v| v["cwd"].as_str().map(std::path::PathBuf::from));
    let context = crate::context::build(cfg, &prompt, cwd.as_deref());
    for note in &context.notes {
        eprintln!("{note}");
    }
    context.block
}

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
/// nothing usable. `since_last_index` is `index::last_index_age`.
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

pub fn update_notice(
    check: Option<&crate::update::UpdateCheck>,
    updating: bool,
    installed: &str,
) -> Option<String> {
    if updating {
        return None;
    }
    let newer = check?.available_against(installed)?;
    Some(format!(
        "rhebok {newer} is available (you have {installed}). Run `rhebok update`, or press Update in `rhebok dashboard`."
    ))
}

/// The most stdin this hook will buffer.
///
/// A `SessionStart` payload is four short fields — a session id, a source, a
/// cwd and a PATH to the transcript, never its contents — so a real one is a
/// few hundred bytes. `read_to_string` has no ceiling of its own, and stdin is
/// whatever the invoker attached: `rhebok hook session-start < /dev/zero`
/// exits in 0.8s having peaked at 992 MB RSS. A timeout bounds how LONG this
/// waits and nothing bounds how MUCH it reads, which is the other half.
///
/// A megabyte, and truncation is safe rather than merely tolerable. Past the
/// cap the JSON no longer parses, `session_source` answers `None`, and the
/// decision treats it as an unknown trigger — which indexes. Since
/// `session_start_decision` denies no source, losing the label costs the
/// accuracy of one `db.log` line and no behaviour at all.
const STDIN_CAP: u64 = 1 << 20;

/// Read stdin to EOF or `STDIN_CAP`, whichever comes first, or give up after
/// `wait`.
///
/// See `STDIN_WAIT` for why a plain `read_to_string` is not safe here.
fn read_stdin_bounded(wait: Duration) -> Option<String> {
    // A LATENCY OPTIMISATION, NOT A SECOND SAFETY NET, and an earlier draft
    // that called it one was measured and found overstated. A terminal never
    // sends EOF on its own, so the read would block until a human pressed
    // ctrl-D — but the timeout below already covers that: with this
    // short-circuit removed, the hook against a real pty still exits, in 0.6s
    // rather than 0.09s. What this buys is those 0.5s on a hook a developer
    // ran by hand; the guarantee is the timeout's.
    //
    // Nothing pins it. The only observable difference is wall-clock, and a
    // sub-second assertion on a debug binary under a loaded machine is a
    // flake, not a pin — so deleting this line leaves the suite green. It is
    // documented here instead of tested, which is the honest version.
    if std::io::stdin().is_terminal() {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    // Detached deliberately. If the read never completes, this process still
    // exits normally and takes the thread with it; joining it would reintroduce
    // exactly the hang the timeout exists to prevent.
    std::thread::spawn(move || {
        let mut buf = String::new();
        let ok = std::io::stdin()
            .lock()
            .take(STDIN_CAP)
            .read_to_string(&mut buf)
            .is_ok();
        let _ = tx.send(ok.then_some(buf));
    });
    rx.recv_timeout(wait).ok().flatten()
}

struct SessionPayload {
    source: Option<String>,
    cwd: Option<std::path::PathBuf>,
}

fn session_payload(wait: Duration) -> SessionPayload {
    let parsed = read_stdin_bounded(wait)
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok());
    SessionPayload {
        source: parsed
            .as_ref()
            .and_then(|v| v["source"].as_str().map(str::to_string)),
        cwd: parsed
            .as_ref()
            .and_then(|v| v["cwd"].as_str().map(std::path::PathBuf::from)),
    }
}

const LOG_ROTATE_LIMIT: u64 = 10 * 1024 * 1024;

fn rotate_log_if_large(log: &std::path::Path) {
    let Ok(meta) = std::fs::metadata(log) else {
        return;
    };
    if meta.len() < LOG_ROTATE_LIMIT {
        return;
    }
    let _ = std::fs::rename(log, log.with_extension("log.1"));
}

pub(crate) fn open_log_for_append(log: &std::path::Path) -> std::io::Result<std::fs::File> {
    rotate_log_if_large(log);
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
}

/// Append one line to `db.log`.
///
/// Not stdout: `SessionStart` stdout is fed to the model as context, so a
/// diagnostic printed there would end up in the conversation. `db.log` is
/// where this hook's indexer subprocess already writes, so a decision line and
/// the run it did or did not produce sit next to each other.
fn log_line(log: &std::path::Path, line: &str) {
    let stamped = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => format!("[{}] {line}\n", d.as_secs()),
        Err(_) => format!("[?] {line}\n"),
    };
    if let Ok(mut f) = open_log_for_append(log) {
        let _ = f.write_all(stamped.as_bytes());
    }
}

fn start_local_embed_process(cfg: &Config, log: &std::path::Path) -> String {
    if let Err(e) = crate::embed::for_config(&cfg.embed) {
        return format!("rhebok: SessionStart cannot embed — {e:#}");
    }
    if std::os::unix::net::UnixStream::connect(crate::local::socket::socket_path()).is_ok() {
        return "rhebok: SessionStart found the local embed process already running".to_string();
    }
    match crate::embed::local::start_server(log) {
        Ok(Some(pid)) => format!(
            "rhebok: SessionStart starting the local embed process in the background — pid {pid}"
        ),
        Ok(None) => format!(
            "rhebok: SessionStart skipped starting the local embed process — one started in the \
             last {}s is still loading",
            EMBED_START_WINDOW.as_secs()
        ),
        Err(e) if crate::embed::local::files_missing(&e) => {
            crate::embed::local::MODEL_FILES_MISSING_NOTE.to_string()
        }
        Err(e) => match crate::embed::local::failed_to_load(&e) {
            Some(reason) => crate::embed::local::load_failed_note(&reason),
            None => format!("rhebok: SessionStart could not start the local embed process — {e:#}"),
        },
    }
}

fn run_session_start(cfg: &Config) {
    let paths = crate::setup::Paths::from_env();
    let log_path = paths.db.with_extension("log");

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
    if cfg.embed.backend == crate::config::EmbedBackend::Local {
        log_line(&log_path, &start_local_embed_process(cfg, &log_path));
    } else if cfg.embed.remote.is_some() {
        match spawn_remote_load(&log_path) {
            Ok(Some(pid)) => log_line(
                &log_path,
                &format!(
                    "rhebok: SessionStart loading the remote embedding model in the background \
                     — pid {pid}"
                ),
            ),
            Ok(None) => log_line(
                &log_path,
                &format!(
                    "rhebok: SessionStart skipped the remote model load — one started in the \
                     last {}s is still running",
                    REMOTE_LOAD_WINDOW.as_secs()
                ),
            ),
            Err(e) => log_line(
                &log_path,
                &format!("rhebok: SessionStart could not start the remote model load — {e}"),
            ),
        }
    } else {
        match crate::embed::for_config(&cfg.embed) {
            Ok(e) => {
                if let Err(err) = e.warm() {
                    if crate::embed::unreachable(&err) {
                        let started = crate::embed::autostart::start_ollama(&cfg.embed, &paths.db);
                        log_line(
                            &log_path,
                            &format!(
                                "rhebok: SessionStart — {}",
                                crate::embed::autostart::unavailable_note(&cfg.embed, &started)
                            ),
                        );
                    }
                }
            }
            Err(e) => log_line(
                &log_path,
                &format!("rhebok: SessionStart cannot embed — {e:#}"),
            ),
        }
    }

    let update_notice = session_update_check(cfg, &paths, &log_path);

    let db = Config::db_path();
    // Log, do not discard. This indexer runs on EVERY session and its output is
    // the only place skipped files, prune counts and model mismatches are
    // reported; sending it to /dev/null made every one of those failures
    // invisible. Appending to one file keeps startup silent without losing it.
    let log = db.with_extension("log");

    // Deciding, rather than always indexing, is the fix for the restart loop —
    // see `REINDEX_INTERVAL`. The decision is recorded either way: a run that
    // silently did not happen is indistinguishable from one that happened and
    // found nothing, which is the failure mode this project keeps shipping.
    let payload = session_payload(STDIN_WAIT);
    let lessons = match crate::memory::lessons_block(cfg, payload.cwd.as_deref()) {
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
    match session_start_decision(source.as_deref(), crate::index::last_index_age(&db)) {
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

fn session_update_check(
    cfg: &Config,
    paths: &crate::setup::Paths,
    log: &std::path::Path,
) -> Option<String> {
    use crate::update::{check_decision, CheckDecision, Status, UpdateCheck};
    if !paths.plugin.is_dir() {
        log_line(
            log,
            "rhebok: SessionStart update check skipped — not installed (no plugin directory)",
        );
        return None;
    }
    let cached = UpdateCheck::read(&paths.update_json);
    match check_decision(cached.as_ref(), crate::update::now(), cfg.update.check) {
        CheckDecision::Skip(why) => log_line(
            log,
            &format!("rhebok: SessionStart update check skipped — {why}"),
        ),
        CheckDecision::Check => {
            let sink = || {
                open_log_for_append(log)
                    .map(std::process::Stdio::from)
                    .unwrap_or_else(|_| std::process::Stdio::null())
            };
            let spawned = std::env::current_exe().and_then(|exe| {
                std::process::Command::new(exe)
                    .args(["update", "--check", "--quiet"])
                    .stdout(sink())
                    .stderr(sink())
                    .spawn()
            });
            match spawned {
                Ok(child) => log_line(
                    log,
                    &format!(
                        "rhebok: SessionStart checking for a newer release — pid {}",
                        child.id()
                    ),
                ),
                Err(e) => log_line(
                    log,
                    &format!("rhebok: SessionStart could not start the update check — {e}"),
                ),
            }
        }
    }
    let updating = Status::running(&paths.update_status).is_some();
    update_notice(cached.as_ref(), updating, env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reap(pid: u32) {
        let mut status = 0;
        unsafe { libc::waitpid(pid as libc::pid_t, &mut status, 0) };
    }

    #[test]
    fn a_fresh_start_marker_suppresses_a_second_spawn() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("db.log");
        let first = spawn_detached(&log, "eload", &["--list"], EMBED_START_WINDOW).unwrap();
        let pid = first.expect("the first start spawns");
        reap(pid);
        assert!(dir.path().join("db.eload").exists());
        let second = spawn_detached(&log, "eload", &["--list"], EMBED_START_WINDOW).unwrap();
        assert_eq!(second, None);
    }

    #[test]
    #[ignore]
    fn a_child_that_holds_still_for_a_process_group_check() {
        std::thread::sleep(Duration::from_secs(30));
    }

    #[test]
    fn a_detached_child_runs_in_its_own_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("db.log");
        let args = [
            "--exact",
            "hook::tests::a_child_that_holds_still_for_a_process_group_check",
            "--ignored",
        ];
        let pid = spawn_detached(&log, "eload", &args, EMBED_START_WINDOW)
            .unwrap()
            .expect("the first start spawns");
        let group = unsafe { libc::getpgid(pid as libc::pid_t) };
        unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
        reap(pid);
        assert_eq!(group, pid as libc::pid_t);
    }

    #[test]
    fn the_embed_server_starts_behind_its_own_marker() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("db.log");
        let pid = spawn_embed_server(&log)
            .unwrap()
            .expect("the first start spawns");
        reap(pid);
        assert!(dir.path().join("db.eload").exists());
        assert_eq!(spawn_embed_server(&log).unwrap(), None);
    }

    #[test]
    fn a_stale_start_marker_allows_a_spawn() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("db.log");
        let marker = dir.path().join("db.eload");
        std::fs::write(&marker, "1").unwrap();
        let stale = std::time::SystemTime::now() - Duration::from_secs(31);
        std::fs::File::options()
            .write(true)
            .open(&marker)
            .unwrap()
            .set_modified(stale)
            .unwrap();
        let spawned = spawn_detached(&log, "eload", &["--list"], EMBED_START_WINDOW).unwrap();
        reap(spawned.expect("a stale marker does not block a start"));
    }
}
