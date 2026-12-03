use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

struct Started {
    path: PathBuf,
    file: (u64, u64),
}

static STARTED: OnceLock<Option<Started>> = OnceLock::new();

fn file_at(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.dev(), meta.ino()))
}

pub fn remember() {
    STARTED.get_or_init(|| {
        let path = std::env::current_exe().ok()?;
        let file = file_at(&path)?;
        Some(Started { path, file })
    });
}

pub fn was_replaced() -> bool {
    STARTED
        .get()
        .and_then(Option::as_ref)
        .is_some_and(|started| file_at(&started.path).is_some_and(|now| now != started.file))
}
