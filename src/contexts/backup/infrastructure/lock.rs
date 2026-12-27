use crate::shared::infrastructure::index_paths::IndexPaths;
use crate::shared::infrastructure::processes::pid_is_alive;
use std::path::Path;

pub struct BackupLock(std::path::PathBuf);

impl BackupLock {
    pub fn acquire(db: &Path) -> Option<BackupLock> {
        let path = IndexPaths::of(db).backup_lock();
        if let Ok(existing) = std::fs::read_to_string(&path) {
            if let Ok(pid) = existing.trim().parse::<u32>() {
                if pid_is_alive(pid) {
                    return None;
                }
            }
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&path, std::process::id().to_string()).ok()?;
        Some(BackupLock(path))
    }

    pub fn is_held(db: &Path) -> bool {
        std::fs::read_to_string(IndexPaths::of(db).backup_lock())
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .is_some_and(pid_is_alive)
    }
}

impl Drop for BackupLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
