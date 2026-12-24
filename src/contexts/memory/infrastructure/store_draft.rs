use super::memory_reader::{pack_dir, store_dir};
use crate::shared::infrastructure::files::{
    copy_dir, publish_shadow, set_aside, shadow_of, sync_files_in,
};
use crate::shared::infrastructure::pack::Pack;
use crate::shared::infrastructure::store::{IndexReader, IndexWriter};
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const UNREADABLE: &str = "the memory store could not be opened; if it is damaged, `rhebok memory \
                          rebuild` restores it from the memories rhebok last published";

pub struct StoreDraft {
    root: PathBuf,
}

impl StoreDraft {
    pub fn copied_from_the_live_store(root: &Path) -> Result<Self> {
        let draft = Self {
            root: root.to_path_buf(),
        };
        draft.clear();
        let live = store_dir(root);
        if live.exists() {
            copy_dir(&live, &draft.store())?;
        }
        Ok(draft)
    }

    pub fn open(&self, dims: usize) -> Result<IndexWriter> {
        IndexWriter::open(&self.store(), dims).context(UNREADABLE)
    }

    pub fn build_pack(&self, store: &IndexReader, dims: usize) -> Result<()> {
        build_pack(store, &self.pack(), dims)
    }

    pub fn replace_the_live_store(self) -> Result<()> {
        sync_files_in(&self.store())?;
        publish_shadow(&store_dir(&self.root), &self.store())?;
        publish_pack(&self.root, &self.pack())
    }

    fn store(&self) -> PathBuf {
        shadow_of(&store_dir(&self.root))
    }

    fn pack(&self) -> PathBuf {
        shadow_of(&pack_dir(&self.root))
    }

    fn clear(&self) {
        let _ = std::fs::remove_dir_all(self.store());
        let _ = std::fs::remove_dir_all(self.pack());
    }
}

impl Drop for StoreDraft {
    fn drop(&mut self) {
        self.clear();
    }
}

pub fn republish_pack(root: &Path, dims: usize) -> Result<()> {
    let shadow = shadow_of(&pack_dir(root));
    let _ = std::fs::remove_dir_all(&shadow);
    let store = IndexReader::open(&store_dir(root), dims).context(UNREADABLE)?;
    build_pack(&store, &shadow, dims)?;
    publish_pack(root, &shadow)
}

pub fn publish_pack(root: &Path, shadow: &Path) -> Result<()> {
    #[cfg(test)]
    PACK_PUBLISHES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let live = pack_dir(root);
    if shadow.exists() {
        return publish_shadow(&live, shadow);
    }
    let _ = std::fs::remove_dir_all(&live);
    Ok(())
}

pub fn finish_an_interrupted_swap(root: &Path) -> Result<()> {
    for live in [store_dir(root), pack_dir(root)] {
        let aside = set_aside(&live);
        if !aside.exists() {
            continue;
        }
        if live.exists() {
            let _ = std::fs::remove_dir_all(&aside);
        } else {
            std::fs::rename(&aside, &live).with_context(|| {
                format!(
                    "could not restore {} to {}",
                    aside.display(),
                    live.display()
                )
            })?;
        }
    }
    Ok(())
}

fn build_pack(store: &IndexReader, dir: &Path, dims: usize) -> Result<()> {
    let model_id = store.get_meta("embed_model")?.unwrap_or_default();
    let rows = store.all_rows_for_pack()?;
    if rows.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    Pack::build(dir, &model_id, dims, rows, &HashMap::new(), &HashMap::new())
}

#[cfg(test)]
pub static PACK_PUBLISHES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
