use std::io::{IsTerminal, Read};
use std::time::Duration;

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
pub(super) const STDIN_WAIT: Duration = Duration::from_millis(500);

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

pub(super) struct SessionPayload {
    pub(crate) source: Option<String>,
    pub(crate) cwd: Option<std::path::PathBuf>,
}

pub(super) fn session_payload(wait: Duration) -> SessionPayload {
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
