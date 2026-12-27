use super::embedded_memory::EmbeddedMemory;
use super::memory_reader::{default_root, pack_dir, store_dir, MemoryReader};
use super::store_draft::{finish_an_interrupted_swap, publish_pack, republish_pack, StoreDraft};
use crate::contexts::corpus::Indexer;
use crate::contexts::embedding::Embedder;
use crate::contexts::memory::domain::error::MemoryBusy;
use crate::contexts::memory::domain::memory::ExportRow;
use crate::shared::domain::config::Config;
use crate::shared::domain::model::Document;
use crate::shared::infrastructure::clock::now_secs;
use crate::shared::infrastructure::files::{copy_dir, publish_shadow};
use crate::shared::infrastructure::index_lock::IndexLock;
use crate::shared::infrastructure::pack::manifest::Manifest;
use crate::shared::infrastructure::store::IndexWriter;
use anyhow::Result;
use std::path::{Path, PathBuf};

const LOCK_RETRIES: u32 = 30;

const LOCK_RETRY: std::time::Duration = std::time::Duration::from_millis(100);

pub enum Change {
    Put(Box<EmbeddedMemory>),
    Delete { doc_id: String },
}

pub enum Decision<T> {
    Leave(T),
    Apply { changes: Vec<Change>, outcome: T },
}

pub struct Batch {
    pub documents: Vec<Document>,
    pub deleted: Vec<String>,
}

pub struct Refilled<T> {
    pub outcome: T,
    pub unreadable_store: Option<PathBuf>,
}

pub struct MemoryRepository {
    root: PathBuf,
}

impl MemoryRepository {
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn at_default_root() -> Self {
        Self::at(default_root())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn reader(&self) -> MemoryReader {
        MemoryReader::at(&self.root)
    }

    pub fn read_again_under_the_lock_if_it_fails<T>(
        &self,
        read: impl Fn(&MemoryReader) -> Result<T>,
    ) -> Result<T> {
        let reader = self.reader();
        match read(&reader) {
            Err(_) if reader.has_a_store() => {
                let _lock = acquire_lock(&self.root)?;
                read(&reader)
            }
            done => done,
        }
    }

    pub fn write<T>(
        &self,
        dims: usize,
        decide: impl FnOnce(&MemoryReader) -> Result<Decision<T>>,
    ) -> Result<T> {
        let _lock = acquire_lock(&self.root)?;
        self.publish_whole_texts(dims)?;
        let (changes, outcome) = match decide(&self.reader())? {
            Decision::Leave(outcome) => return Ok(outcome),
            Decision::Apply { changes, outcome } => (changes, outcome),
        };
        let draft = StoreDraft::copied_from_the_live_store(&self.root)?;
        let store = draft.open(dims)?;
        apply(&store, &changes)?;
        draft.build_pack(&store, dims)?;
        drop(store);
        draft.replace_the_live_store()?;
        Ok(outcome)
    }

    pub fn write_batch<T>(
        &self,
        embedder: Box<dyn Embedder>,
        cfg: &Config,
        decide: impl FnOnce(&MemoryReader) -> Result<(Batch, T)>,
    ) -> Result<T> {
        let dims = embedder.dimensions();
        let mut quiet_cfg = cfg.clone();
        quiet_cfg.embed.contextual = false;
        quiet_cfg.embed.chunk_tokens = Config::default().embed.chunk_tokens;
        quiet_cfg.embed.dimensions = dims;
        quiet_cfg.entities.enabled = false;

        let _lock = acquire_lock(&self.root)?;
        self.publish_whole_texts(dims)?;
        let (batch, outcome) = decide(&self.reader())?;
        if batch.documents.is_empty() {
            return Ok(outcome);
        }
        let draft = StoreDraft::copied_from_the_live_store(&self.root)?;
        let idx = Indexer::new(draft.open(dims)?, embedder, quiet_cfg).silent();
        idx.index_documents(&batch.documents)?;
        for doc_id in &batch.deleted {
            idx.store().delete_document(doc_id)?;
        }
        draft.build_pack(idx.store(), dims)?;
        drop(idx);
        draft.replace_the_live_store()?;
        Ok(outcome)
    }

    pub fn replace_with_a_refilled_store<T>(
        &self,
        dims: usize,
        refill: impl FnOnce(Vec<ExportRow>, &MemoryRepository) -> Result<T>,
    ) -> Result<Refilled<T>> {
        let _lock = acquire_lock(&self.root)?;
        let (rows, unreadable) = match self.reader().export_rows(dims) {
            Ok(rows) => (rows, false),
            Err(e) => match self.reader().published_rows() {
                Ok(rows) if !rows.is_empty() => (rows, true),
                _ => return Err(e),
            },
        };
        let fresh_root = self.root.join("fresh");
        let _ = std::fs::remove_dir_all(&fresh_root);
        let fresh = MemoryRepository::at(&fresh_root);
        let outcome = refill(rows, &fresh)?;
        let mut unreadable_store = None;
        if fresh.reader().has_a_store() {
            if unreadable {
                unreadable_store = Some(self.keep_a_copy_of_the_unreadable_store()?);
            }
            self.take_over(&fresh)?;
        }
        let _ = std::fs::remove_dir_all(&fresh_root);
        Ok(Refilled {
            outcome,
            unreadable_store,
        })
    }

    fn take_over(&self, fresh: &MemoryRepository) -> Result<()> {
        publish_shadow(&store_dir(&self.root), &store_dir(&fresh.root))?;
        publish_pack(&self.root, &pack_dir(&fresh.root))
    }

    fn keep_a_copy_of_the_unreadable_store(&self) -> Result<PathBuf> {
        let kept = self.root.join(format!("db.unreadable-{}", now_secs()));
        copy_dir(&store_dir(&self.root), &kept)?;
        Ok(kept)
    }

    fn publish_whole_texts(&self, dims: usize) -> Result<()> {
        if self.reader().lists_whole_texts() {
            return Ok(());
        }
        republish_pack(&self.root, dims)
    }

    pub fn republish_a_pack_from_an_older_version(&self, dims: usize) -> Result<bool> {
        let up_to_date = !Manifest::was_written_by_an_older_pack_builder(&pack_dir(&self.root))
            && self.reader().lists_whole_texts();
        if up_to_date {
            return Ok(false);
        }
        let _lock = acquire_lock(&self.root)?;
        republish_pack(&self.root, dims)?;
        Ok(true)
    }
}

fn apply(store: &IndexWriter, changes: &[Change]) -> Result<()> {
    store.in_transaction(|store| {
        changes.iter().try_for_each(|change| match change {
            Change::Put(memory) => memory.put(store),
            Change::Delete { doc_id } => store.delete_document(doc_id),
        })
    })
}

pub(crate) fn acquire_lock(root: &Path) -> Result<IndexLock> {
    std::fs::create_dir_all(root)?;
    let db = store_dir(root);
    for _ in 0..LOCK_RETRIES {
        if let Some(lock) = IndexLock::acquire(&db) {
            finish_an_interrupted_swap(root)?;
            return Ok(lock);
        }
        std::thread::sleep(LOCK_RETRY);
    }
    Err(MemoryBusy.into())
}

#[cfg(test)]
mod tests {
    use super::super::store_draft::PACK_PUBLISHES;
    use super::super::test_support::{CountingEmbedder, PUBLISH_TEST_LOCK};
    use super::*;
    use crate::shared::domain::model::{Document, SourceType};
    use std::sync::atomic::Ordering;

    fn squash_lesson() -> Change {
        let document = Document::new(
            SourceType::Memory,
            "memory://lesson/abc",
            "a lesson",
            "Squash the branch before the PR is opened, and again after review fixes land.",
        );
        Change::Put(Box::new(
            EmbeddedMemory::embed(document, &CountingEmbedder).unwrap(),
        ))
    }

    #[test]
    fn applying_changes_commits_no_write_on_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let store = IndexWriter::open(dir.path(), 4).unwrap();
        let before = store.autocommitted_writes();
        apply(&store, &[squash_lesson()]).unwrap();
        assert_eq!(store.autocommitted_writes(), before);
        assert_eq!(store.count_documents().unwrap(), 1);
    }

    #[test]
    fn a_write_publishes_the_pack_once_and_a_decision_to_leave_publishes_nothing() {
        let _guard = PUBLISH_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let repository = MemoryRepository::at(dir.path().join("memory"));
        let before = PACK_PUBLISHES.load(Ordering::SeqCst);
        repository.write(4, |_| Ok(Decision::Leave(()))).unwrap();
        assert_eq!(PACK_PUBLISHES.load(Ordering::SeqCst), before);
        assert!(!store_dir(&repository.root).exists());
        let changes = vec![squash_lesson()];
        let outcome = ();
        repository
            .write(4, |_| Ok(Decision::Apply { changes, outcome }))
            .unwrap();
        assert_eq!(PACK_PUBLISHES.load(Ordering::SeqCst), before + 1);
    }

    #[test]
    fn a_change_that_fails_leaves_the_earlier_ones_unwritten() {
        let dir = tempfile::tempdir().unwrap();
        let store = IndexWriter::open(dir.path(), 4).unwrap();
        let without_vectors =
            Document::new(SourceType::Memory, "memory://lesson/def", "other", "Text.");
        let missing = Change::Put(Box::new(EmbeddedMemory::reusing_stored_vectors(
            without_vectors,
        )));
        apply(&store, &[squash_lesson(), missing]).unwrap_err();
        assert_eq!(store.count_documents().unwrap(), 0);
    }
}
