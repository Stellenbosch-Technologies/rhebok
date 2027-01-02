use super::files::{set_aside, shadow_of};
use std::path::{Path, PathBuf};

pub const EMBED_LOAD_MARKER: &str = "eload";
pub const REMOTE_LOAD_MARKER: &str = "rload";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexPaths {
    db: PathBuf,
}

impl IndexPaths {
    pub fn of(db: impl Into<PathBuf>) -> Self {
        Self { db: db.into() }
    }

    pub fn beside(sibling: &Path) -> Self {
        Self::of(sibling)
    }

    pub fn has_no_index_yet(&self) -> bool {
        !self.db.exists() && !self.set_aside().exists()
    }

    pub fn shadow(&self) -> PathBuf {
        shadow_of(&self.db)
    }

    pub fn set_aside(&self) -> PathBuf {
        set_aside(&self.db)
    }

    /// Where the stat map lives: a plain file beside the database, NOT inside it.
    ///
    /// It was originally a row in `IndexMeta`, which meant the pre-flight check had
    /// to open the live store to read it — and LadybugDB takes an exclusive OS file
    /// lock, so that reopened exactly the reader-blocking window the shadow swap
    /// exists to close. `the_hook_can_still_read_during_a_reindex` caught it:
    /// `status` reported 0 documents while an index was starting up.
    ///
    /// A side file also makes the no-op path touch no database at all.
    pub fn stamps(&self) -> PathBuf {
        self.db.with_extension("stamps")
    }

    pub fn extraction_stamp(&self) -> PathBuf {
        self.db.with_extension("entities")
    }

    pub fn summaries_failed(&self) -> PathBuf {
        self.db.with_extension("summaries-failed")
    }

    pub fn progress(&self) -> PathBuf {
        self.db.with_extension("progress")
    }

    pub fn index_run(&self) -> PathBuf {
        self.db.with_extension("indexrun")
    }

    pub fn indexing_backend(&self) -> PathBuf {
        self.db.with_extension("ibackend")
    }

    pub fn backfill_marker(&self) -> PathBuf {
        self.db.with_extension("backfill")
    }

    pub fn query_marker(&self, pid: u32) -> PathBuf {
        self.db.with_extension(format!("qwait.{pid}"))
    }

    pub fn query_marker_prefix(&self) -> Option<String> {
        Some(format!("{}.qwait.", self.db.file_stem()?.to_str()?))
    }

    pub fn session_marker(&self, session: &str) -> PathBuf {
        self.db.with_extension(format!("mod.{session}"))
    }

    pub fn session_marker_prefix(&self) -> Option<String> {
        Some(format!("{}.mod.", self.db.file_stem()?.to_str()?))
    }

    pub fn usage(&self) -> PathBuf {
        self.db.with_extension("usage.json")
    }

    pub fn staged_usage(&self, pid: u32) -> PathBuf {
        self.db.with_extension(format!("usage.json.{pid}.tmp"))
    }

    pub fn usage_log(&self, pid: u32) -> PathBuf {
        self.db.with_extension(format!("usage.{pid}"))
    }

    pub fn usage_log_prefix(&self) -> String {
        let name = self.db.file_name().and_then(|s| s.to_str());
        format!("{}.usage.", name.unwrap_or("db"))
    }

    pub fn dashboard_record(&self, pid: u32) -> PathBuf {
        self.db.with_extension(format!("dashboard.{pid}"))
    }

    pub fn dashboard_record_prefix(&self) -> Option<String> {
        Some(format!("{}.dashboard.", self.db.file_name()?.to_str()?))
    }

    pub fn log(&self) -> PathBuf {
        self.db.with_extension("log")
    }

    pub fn ollama_log(&self) -> PathBuf {
        self.db.with_extension("ollama.log")
    }

    pub fn ollama_starts(&self) -> PathBuf {
        self.db.with_extension("ostart")
    }

    pub fn reranker_log(&self) -> PathBuf {
        self.db.with_extension("reranker.log")
    }

    pub fn reranker_starts(&self) -> PathBuf {
        self.db.with_extension("rstart")
    }

    pub fn embed_socket(&self) -> PathBuf {
        self.db.with_extension("embed.sock")
    }

    pub fn embed_load_marker(&self) -> PathBuf {
        self.db.with_extension(EMBED_LOAD_MARKER)
    }

    pub fn embed_load_failure(&self) -> PathBuf {
        self.db.with_extension("efail")
    }

    pub fn embed_setup(&self) -> PathBuf {
        self.db.with_extension("embedsetup")
    }

    pub fn embed_setup_outcome(&self) -> PathBuf {
        self.db.with_extension("embedsetup.outcome")
    }

    pub fn backup_lock(&self) -> PathBuf {
        self.db.with_extension("backup.lock")
    }

    pub fn backup_log(&self) -> PathBuf {
        self.db.with_extension("backup.log")
    }

    pub fn backup_stamp(&self) -> PathBuf {
        self.db.with_extension("backup.stamp")
    }

    pub fn backup_staging(&self) -> PathBuf {
        self.db.with_extension("backup.staging")
    }

    pub fn restore_staging(&self) -> PathBuf {
        self.db.with_extension("restore.staging")
    }
}
