/// Where the stat map lives: a plain file beside the database, NOT inside it.
///
/// It was originally a row in `IndexMeta`, which meant the pre-flight check had
/// to open the live store to read it — and LadybugDB takes an exclusive OS file
/// lock, so that reopened exactly the reader-blocking window the shadow swap
/// exists to close. `the_hook_can_still_read_during_a_reindex` caught it:
/// `status` reported 0 documents while an index was starting up.
///
/// A side file also makes the no-op path touch no database at all.
pub(crate) fn stamp_path(db: &std::path::Path) -> std::path::PathBuf {
    db.with_extension("stamps")
}

pub(crate) fn no_index_yet(db: &std::path::Path) -> bool {
    !db.exists() && !db.with_extension("old").exists()
}
