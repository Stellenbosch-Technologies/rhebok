use crate::shared::infrastructure::index_paths::IndexPaths;
use crate::shared::infrastructure::processes::pid_is_alive;

/// Marker a query-serving process drops while it embeds, so bulk indexing
/// yields the (single-slot) Ollama queue to it.
///
/// Ollama runs embedding with one server slot, so a query that arrives behind
/// a bulk batch waits for the whole queue. Measured: 7.8s, 15.3s and 7.9s for
/// a single query embed during a large index, against the hook's query
/// budget — so for the duration of any real index, the prompt hook silently
/// injected nothing. That window bit three separate times (two contaminated
/// benchmarks, then the user's first live test of the plugin) before this fix.
///
/// The protocol is files and no IPC: a reader writes ITS OWN marker before its
/// query and removes it when its last query on this process finishes; each
/// indexing worker sleeps between batches while ANY marker beside the database
/// is fresh.
///
/// One marker per reader PROCESS (`db.qwait.<pid>`), not one shared file. A
/// single shared path cannot be removed safely: the hook and the dashboard's
/// `/api/search` both announce on it with no refcount, so the dashboard's
/// guard dropping first deleted the hook's still-live marker and indexing
/// stopped yielding to it. Never removing it instead made every finished query
/// leave a fresh marker behind, and the indexer then slept the full staleness
/// window (~3s) at the next document boundary rather than resuming in ~200ms —
/// about a minute of dead time over a few-hundred-document index with twenty prompts
/// in it. Per-PID files have neither problem: a guard only ever removes the
/// file it wrote, and within one process a refcount keeps the file alive until
/// the last concurrent guard is gone.
///
/// A crashed reader still leaves a marker, so only a RECENT mtime counts:
/// staleness bounds the wait even when nobody cleans up.
pub fn query_marker_path(db: &std::path::Path) -> std::path::PathBuf {
    IndexPaths::of(db).query_marker(std::process::id())
}

/// How fresh a marker must be to still mean "a query is running".
const MARKER_FRESH: std::time::Duration = std::time::Duration::from_secs(3);

/// Live `QueryPriority` guards in THIS process, per marker path. The file is
/// one per process, so it may only be removed once the last guard holding it
/// is gone — two dashboard searches served on two threads share a pid and
/// therefore a path, the way the hook and the dashboard used to share one
/// globally. Keyed by path rather than a bare counter because a process may
/// legitimately announce against more than one database (the test binary
/// does).
static ANNOUNCED: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, usize>>,
> = std::sync::LazyLock::new(Default::default);

/// RAII guard: this process's marker is present on disk for the lifetime of a
/// query embed, and removed when the last live guard drops.
pub struct QueryPriority(std::path::PathBuf);

impl QueryPriority {
    pub fn announce(db: &std::path::Path) -> QueryPriority {
        let p = query_marker_path(db);
        let mut live = ANNOUNCED.lock().unwrap_or_else(|e| e.into_inner());
        *live.entry(p.clone()).or_insert(0) += 1;
        let _ = std::fs::write(&p, b"q");
        QueryPriority(p)
    }
}

impl Drop for QueryPriority {
    fn drop(&mut self) {
        // Only the LAST guard on this path removes the file, and it only ever
        // removes this process's own marker — another reader's marker is never
        // touched, which is what made removal unsafe before.
        let mut live = ANNOUNCED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = live.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                live.remove(&self.0);
                let _ = std::fs::remove_file(&self.0);
            }
        }
    }
}

fn any_marker_within(db: &std::path::Path, within: std::time::Duration) -> bool {
    let (Some(dir), Some(prefix)) = (db.parent(), IndexPaths::of(db).query_marker_prefix()) else {
        return false;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|e| {
        e.file_name()
            .to_str()
            .is_some_and(|n| n.starts_with(&prefix))
            && e.metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age < within)
    })
}

/// True while any reader process has a fresh marker beside `db`.
fn a_query_is_waiting(db: &std::path::Path) -> bool {
    any_marker_within(db, MARKER_FRESH)
}

pub fn sweep_dead_query_markers(db: &std::path::Path) {
    let (Some(dir), Some(prefix)) = (db.parent(), IndexPaths::of(db).query_marker_prefix()) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let owner = entry
            .file_name()
            .to_str()
            .and_then(|n| n.strip_prefix(&prefix))
            .and_then(|pid| pid.parse::<u32>().ok());
        if owner.is_some_and(|pid| !pid_is_alive(pid)) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

pub fn a_query_was_seen_within(db: &std::path::Path, within: std::time::Duration) -> bool {
    any_marker_within(db, within)
}

/// Sleep while any reader's query marker is fresh, up to `cap`.
pub(crate) fn yield_to_queries(db: &std::path::Path, cap: std::time::Duration) {
    let start = std::time::Instant::now();
    while start.elapsed() < cap {
        if !a_query_is_waiting(db) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}
