use crate::contexts::backup::domain::age::describe_age_at;
use crate::shared::infrastructure::index_paths::IndexPaths;
use anyhow::Result;
use std::path::Path;

pub fn stamp_path(db: &Path) -> std::path::PathBuf {
    IndexPaths::of(db).backup_stamp()
}

pub fn write_stamp(db: &Path) -> Result<()> {
    let path = stamp_path(db);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(
        path,
        chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    )?;
    Ok(())
}

pub fn read_stamp(db: &Path) -> Option<chrono::DateTime<chrono::Utc>> {
    let raw = std::fs::read_to_string(stamp_path(db)).ok()?;
    chrono::DateTime::parse_from_rfc3339(raw.trim())
        .ok()
        .map(|d| d.with_timezone(&chrono::Utc))
}

pub fn describe_age(stamp: Option<chrono::DateTime<chrono::Utc>>) -> String {
    describe_age_at(stamp, chrono::Utc::now())
}
