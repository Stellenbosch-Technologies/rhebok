use crate::contexts::corpus::infrastructure::discover::Kind;
use crate::shared::infrastructure::index_paths::IndexPaths;

const LINKED_FILE_STAMP: &str = "links1";
const SESSION_STAMP: &str = "session1";

pub(crate) fn stamp_for(kind: Kind, path: &std::path::Path) -> Option<String> {
    let base = stamp(path)?;
    Some(match kind {
        Kind::Markdown | Kind::Pdf => format!("{LINKED_FILE_STAMP}:{base}"),
        Kind::Session(_) => format!("{SESSION_STAMP}:{base}"),
    })
}

/// A cheap fingerprint of a file: modification time and size.
///
/// This is the `git status` trick. Content hashing already stops unchanged
/// documents being re-embedded, but only AFTER the file has been read, parsed
/// and chunked — and the transcript corpus measured 157MB of JSONL, re-parsed
/// in full on every single run, including runs where nothing had changed.
/// Comparing a stat against the previous stat skips the read entirely.
///
/// Mtime can lie (a restored backup, a clock change). That is safe here
/// because it only decides whether to LOOK at a file; the content hash still
/// decides whether to re-embed, so a false "unchanged" is the only risk and it
/// resolves the moment the file is touched again.
pub(crate) fn stamp(path: &std::path::Path) -> Option<String> {
    let m = std::fs::metadata(path).ok()?;
    let secs = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(format!("{secs}:{}", m.len()))
}

pub(crate) fn load_stamps(db: &std::path::Path) -> std::collections::HashMap<String, String> {
    std::fs::read_to_string(IndexPaths::of(db).stamps())
        .ok()
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default()
}

pub(crate) fn save_stamps(db: &std::path::Path, m: &std::collections::HashMap<String, String>) {
    if let Ok(j) = serde_json::to_string(m) {
        let _ = std::fs::write(IndexPaths::of(db).stamps(), j);
    }
}

/// How long ago the last SUCCESSFUL index published, or `None` if none ever has.
///
/// `save_stamps` runs only after `publish_shadow` returns, so `db.stamps`'
/// mtime is a "last good run" marker that is DERIVED rather than journalled —
/// the same pattern as the stamp map itself and as `chunks_without_vectors`.
/// There is no separate state file that can disagree with what happened.
///
/// `hook::session_start_decision` rate-limits on this. One property matters
/// there and is easy to miss: the unchanged-corpus fast path in
/// `reindex` returns BEFORE `save_stamps`, so a no-op run does not
/// advance the mtime. The limit therefore suppresses exactly the runs that
/// cost something and leaves the free ones alone — and, read the other way
/// round, it does not bind at all while every run is free. See
/// `hook::REINDEX_INTERVAL` for why that second reading matters.
///
/// Every failure — no file, an unreadable mtime, a clock that moved backwards
/// so `elapsed()` errors — reads as `None`, which means "index". Refusing to
/// index because a timestamp looked odd is the failure that hides.
pub fn last_index_age(db: &std::path::Path) -> Option<std::time::Duration> {
    std::fs::metadata(IndexPaths::of(db).stamps())
        .ok()?
        .modified()
        .ok()?
        .elapsed()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contexts::corpus::domain::index_run::OcrPass;
    use crate::contexts::corpus::infrastructure::discover::{discover_stat_first_with, Deferral};
    use crate::shared::domain::config::Config;

    #[test]
    fn a_deleted_files_stamp_does_not_survive_the_next_save() {
        let corpus = tempfile::tempdir().unwrap();
        std::fs::write(corpus.path().join("a.md"), "# A\n\nOne.").unwrap();
        let b_path = corpus.path().join("b.md");
        std::fs::write(&b_path, "# B\n\nTwo.").unwrap();
        let cfg = Config {
            sources: vec![corpus.path().to_path_buf()],
            index_transcripts: false,
            ..Config::default()
        };
        let db = corpus.path().join("db");

        let (_found, fresh) = discover_stat_first_with(
            &cfg,
            &std::collections::HashMap::new(),
            Deferral::Allowed,
            OcrPass::Skip,
        )
        .unwrap();
        assert_eq!(fresh.len(), 2);
        save_stamps(&db, &fresh);

        std::fs::remove_file(&b_path).unwrap();
        let stamps = load_stamps(&db);
        let (_found2, fresh2) =
            discover_stat_first_with(&cfg, &stamps, Deferral::Allowed, OcrPass::Skip).unwrap();
        save_stamps(&db, &fresh2);

        let reloaded = load_stamps(&db);
        assert_eq!(reloaded.len(), 1);
        assert!(reloaded.keys().all(|uri| !uri.ends_with("b.md")));
    }
}
