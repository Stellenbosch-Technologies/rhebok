use anyhow::{Context, Result};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Recursively copies a directory. Seeds the shadow index from the live one so
/// incremental indexing keeps working across the swap, and takes the
/// consistent snapshot `rhebok::backup` archives — both callers need
/// `graph.kz` and `graph.kz.wal` copied as a pair.
pub fn copy_dir(src: &std::path::Path, dst: &std::path::Path) -> Result<()> {
    std::fs::create_dir_all(dst).with_context(|| format!("create {}", dst.display()))?;
    for entry in std::fs::read_dir(src).with_context(|| format!("read {}", src.display()))? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)
                .with_context(|| format!("copy {} -> {}", from.display(), to.display()))?;
        }
    }
    Ok(())
}

pub fn shadow_of(live: &Path) -> PathBuf {
    live.with_extension("new")
}

pub fn set_aside(live: &Path) -> PathBuf {
    live.with_extension("old")
}

/// Swaps `shadow` into `live` with a double rename, and its ENOTEMPTY retry.
///
/// Factored out of `reindex_swap_with` so `compact_swap` publishes its own
/// shadow through the identical dance rather than a second copy of it that
/// could drift. The caller must have already dropped whatever `IndexWriter` built
/// the shadow — renaming a directory whose database lock is still held
/// leaves the swapped-in copy unopenable.
pub(crate) fn publish_shadow(live: &std::path::Path, shadow: &std::path::Path) -> Result<()> {
    let old = set_aside(live);
    let _ = std::fs::remove_dir_all(&old);
    if live.exists() {
        std::fs::rename(live, &old)?;
    }
    // Between the two renames `live` does not exist. A reader that opened the
    // database in that window used to CREATE an empty one there, and this
    // rename would then fail with ENOTEMPTY — aborting the swap and leaving
    // that empty database as the live index, with the real one stranded in
    // `.old`. Readers now open non-creating (`IndexReader::open`); this
    // retry covers whatever still loses the race. `old` is not removed until
    // the swap has actually succeeded, so a hard failure is recoverable.
    if let Err(first) = std::fs::rename(shadow, live) {
        let _ = std::fs::remove_dir_all(live);
        std::fs::rename(shadow, live).with_context(|| {
            format!(
                "could not swap the new index into {} ({first}); \
                 the previous index is intact at {}",
                live.display(),
                old.display()
            )
        })?;
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

pub fn sync_files_in(dir: &Path) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
        let path = entry?.path();
        std::fs::File::open(&path)
            .and_then(|file| file.sync_all())
            .with_context(|| format!("sync {}", path.display()))?;
    }
    Ok(())
}

static TEMP_COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn staging_path(path: &Path) -> PathBuf {
    let n = TEMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(".{name}.{}.{n}.tmp", std::process::id()))
}

pub fn replace_file(path: &Path, bytes: &[u8], mode: Option<u32>) -> Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let staged = staging_path(path);
    let result = (|| -> Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode.unwrap_or(0o644))
            .open(&staged)
            .with_context(|| format!("creating {}", staged.display()))?;
        let permissions = match (mode, std::fs::metadata(path)) {
            (Some(mode), _) => Some(std::fs::Permissions::from_mode(mode)),
            (None, Ok(meta)) => Some(meta.permissions()),
            (None, Err(_)) => None,
        };
        if let Some(permissions) = permissions {
            file.set_permissions(permissions)?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&staged, path).with_context(|| format!("replacing {}", path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    result?;
    if let Ok(handle) = std::fs::File::open(dir) {
        let _ = handle.sync_all();
    }
    Ok(())
}
