use crate::shared::infrastructure::index_paths::IndexPaths;

/// Prevents two `rhebok index` runs at once.
///
/// The shadow swap solves reader-vs-writer; this solves writer-vs-writer. They
/// are separate problems and the swap does not subsume this one.
///
/// Two indexers used to be serialised only by accident: both opened the same
/// `db.new`, so LadybugDB's file lock rejected the second. But the `copy_dir`
/// seeding and the `remove_dir_all`/`rename` orchestration all run OUTSIDE that
/// lock. A peer reproduced the resulting damage on a 20-note corpus with two
/// staggered indexers: B failed with a bare `No such file or directory` — an
/// `io::Error`, not a LadybugDB message — and afterwards only `db.old` survived.
/// `rhebok status` then reported 0 documents. B's `remove_dir_all(&shadow)` had
/// deleted A's in-progress shadow after A already renamed `live` to `old`, so
/// A's final rename found nothing to move.
///
/// Hence: acquire before the FIRST filesystem mutation, not merely before the
/// database is opened.
///
/// A lock whose owning pid is gone is stale and gets reclaimed. A crashed run
/// must not wedge indexing forever and leave the user's notes silently
/// unsearchable with no explanation.
pub struct IndexLock(std::path::PathBuf);

impl IndexLock {
    pub fn acquire(db: &std::path::Path) -> Option<IndexLock> {
        let path = db.with_extension("lock");
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let staged = StagedPidfile::write(&path)?;
        for _ in 0..2 {
            match std::fs::hard_link(&staged.0, &path) {
                Ok(()) => return Some(IndexLock(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if IndexLock::is_held(db) {
                        return None;
                    }
                    let _ = std::fs::remove_file(&path);
                }
                Err(_) => return None,
            }
        }
        None
    }
}

struct StagedPidfile(std::path::PathBuf);

impl StagedPidfile {
    fn write(lock: &std::path::Path) -> Option<StagedPidfile> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let pid = std::process::id();
        let staged = StagedPidfile(lock.with_extension(format!("lock.{pid}.{n}")));
        std::fs::write(&staged.0, pid.to_string()).ok()?;
        Some(staged)
    }
}

impl Drop for StagedPidfile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl IndexLock {
    /// Is another process holding the writer lock right now?
    pub fn is_held(db: &std::path::Path) -> bool {
        IndexLock::holder(db).is_some()
    }

    pub fn holder(db: &std::path::Path) -> Option<u32> {
        std::fs::read_to_string(db.with_extension("lock"))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .filter(|pid| pid_alive(*pid))
    }
}

/// Public wrapper so the CLI can discard a progress file left by a dead run.
pub(crate) struct BackfillMarker(std::path::PathBuf);

impl BackfillMarker {
    pub(crate) fn claim(db: &std::path::Path) -> BackfillMarker {
        let path = backfill_marker_path(db);
        let _ = std::fs::write(&path, std::process::id().to_string());
        BackfillMarker(path)
    }
}

impl Drop for BackfillMarker {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn backfill_marker_path(db: &std::path::Path) -> std::path::PathBuf {
    IndexPaths::of(db).backfill_marker()
}

pub fn backfill_is_running(db: &std::path::Path) -> bool {
    std::fs::read_to_string(backfill_marker_path(db))
        .ok()
        .and_then(|pid| pid.trim().parse::<u32>().ok())
        .is_some_and(pid_is_alive)
}

pub fn an_index_run_is_in_progress(db: &std::path::Path) -> bool {
    IndexLock::is_held(db) || backfill_is_running(db)
}

pub fn pid_is_alive(pid: u32) -> bool {
    pid_alive(pid)
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Is a process with this pid running?
///
/// Errs toward "alive": a false negative steals the lock from a running
/// indexer, which is the failure this whole mechanism exists to prevent, while
/// a false positive only makes the next run skip.
#[cfg(unix)]
pub(crate) fn pid_alive(pid: u32) -> bool {
    // Signal 0 performs error checking without sending a signal.
    if unsafe { libc::kill(pid as i32, 0) } == 0 {
        return true;
    }
    // EPERM means the process EXISTS but belongs to another user — we are not
    // permitted to signal it. Treating that as dead let one user's `rhebok`
    // reclaim a lock another user's live indexer was holding. Only ESRCH ("no
    // such process") actually means dead.
    std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Without `kill`, liveness cannot be probed. Returning `false` here declared
/// every lock stale, so the lock did nothing at all on these platforms;
/// returning `true` makes a crashed run require one manual lockfile deletion
/// instead of silently allowing concurrent writers.
#[cfg(not(unix))]
pub(crate) fn pid_alive(_pid: u32) -> bool {
    true
}
