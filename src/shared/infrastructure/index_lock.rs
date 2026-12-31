use crate::shared::infrastructure::index_paths::IndexPaths;
use crate::shared::infrastructure::processes::pid_is_alive;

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
pub struct IndexLock(std::path::PathBuf, Option<FileId>);

type FileId = (u64, u64);

impl IndexLock {
    pub fn acquire(db: &std::path::Path) -> Option<IndexLock> {
        let path = IndexLock::file(db);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let staged = StagedPidfile::write(&path)?;
        let id = file_id(&staged.0);
        for _ in 0..3 {
            match std::fs::hard_link(&staged.0, &path) {
                Ok(()) => return Some(IndexLock(path, id)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if IndexLock::is_held(db) {
                        return None;
                    }
                    reclaim_stale(&path);
                }
                Err(_) => return None,
            }
        }
        None
    }
}

/// Moves the stale lock at `path` aside with a rename, which only one process
/// can win, then re-checks the pid of the file it actually moved. A dead pid is
/// removed; a live one means another process linked a fresh lock in between,
/// so it is linked back under `path`.
fn reclaim_stale(path: &std::path::Path) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let moved = path.with_extension(format!("lock.reclaim.{}.{n}", std::process::id()));
    if std::fs::rename(path, &moved).is_err() {
        return;
    }
    if pidfile_holder(&moved).is_none() {
        let _ = std::fs::remove_file(&moved);
        return;
    }
    if std::fs::hard_link(&moved, path).is_ok() {
        let _ = std::fs::remove_file(&moved);
    }
}

#[cfg(unix)]
fn file_id(path: &std::path::Path) -> Option<FileId> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

#[cfg(not(unix))]
fn file_id(_path: &std::path::Path) -> Option<FileId> {
    None
}

fn pidfile_holder(file: &std::path::Path) -> Option<u32> {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|pid| pid_is_alive(*pid))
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
        pidfile_holder(&IndexLock::file(db))
    }

    pub fn file(db: &std::path::Path) -> std::path::PathBuf {
        db.with_extension("lock")
    }
}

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

impl Drop for IndexLock {
    fn drop(&mut self) {
        if file_id(&self.0) == self.1 {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}
