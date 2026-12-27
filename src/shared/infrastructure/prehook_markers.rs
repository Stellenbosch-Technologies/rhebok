use super::index_paths::IndexPaths;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const STALE_MARKER_AGE: Duration = Duration::from_secs(7 * 24 * 3600);

fn safe_session(session: &str) -> Option<&str> {
    let ok = !session.is_empty()
        && session.len() <= 128
        && session
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then_some(session)
}

pub fn marker(db: &Path, session: &str) -> Option<PathBuf> {
    safe_session(session).map(|s| IndexPaths::of(db).session_marker(s))
}

pub fn mark_mod_running(db: &Path, session: &str) -> std::io::Result<bool> {
    let Some(path) = marker(db, session) else {
        return Ok(false);
    };
    std::fs::write(path, b"")?;
    Ok(true)
}

pub fn mod_is_running(db: &Path, session: &str) -> bool {
    marker(db, session).is_some_and(|p| p.exists())
}

pub fn sweep_stale_markers(db: &Path, max_age: Duration) {
    let (Some(dir), Some(prefix)) = (db.parent(), IndexPaths::of(db).session_marker_prefix())
    else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.starts_with(&prefix));
        let stale = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > max_age);
        if ours && stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
