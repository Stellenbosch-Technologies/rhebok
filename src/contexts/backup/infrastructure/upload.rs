use crate::contexts::backup::crypto::{self, Key};
use crate::contexts::backup::manifest::{
    self, blob_key, index_key, memory_key, FileEntry, IndexEntry, LatestPointer, Manifest,
    MemoryEntry,
};
use crate::contexts::backup::remote::Remote;
use crate::contexts::backup::snapshot;
use crate::contexts::memory;
use crate::shared::domain::config::Config;
use crate::shared::infrastructure::index_paths::IndexPaths;
use crate::shared::infrastructure::store::IndexReader;
use anyhow::{Context, Result};
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct BackupStats {
    pub uploaded: usize,
    pub deduped: usize,
    pub bytes: u64,
    pub generation: String,
}

pub fn back_up(cfg: &Config, remote: &dyn Remote, key: Option<&Key>) -> Result<BackupStats> {
    let present: std::collections::HashSet<String> = remote
        .list("blobs/")
        .context("could not list existing blobs")?
        .into_iter()
        .map(|o| o.key)
        .collect();
    let present_index: std::collections::HashSet<String> = remote
        .list("index/")
        .context("could not list existing index snapshots")?
        .into_iter()
        .map(|o| o.key)
        .collect();

    let key_id = key.map(|k| k.id());
    let staging = IndexPaths::of(Config::db_path()).backup_staging();
    let _ = std::fs::remove_dir_all(&staging);

    let result = (|| -> Result<BackupStats> {
        let mut stats = BackupStats::default();
        let mut m = Manifest::new(key);

        for item in snapshot::collect(cfg)? {
            let object = blob_key(key_id.as_deref(), &item.hash);
            m.files.push(FileEntry {
                path: item.rel.clone(),
                hash: item.hash.clone(),
                size: item.size,
                mode: item.mode,
            });
            if present.contains(&object) {
                stats.deduped += 1;
                continue;
            }
            let payload = match key {
                Some(k) => crypto::seal_bytes(k, &item.hash, &item.bytes)?,
                None => item.bytes.clone(),
            };
            stats.bytes += payload.len() as u64;
            remote
                .put_bytes(&object, &payload)
                .with_context(|| format!("could not upload {}", item.rel))?;
            stats.uploaded += 1;
        }

        std::fs::create_dir_all(&staging).context("could not create a staging directory")?;

        if let Some(archive) = snapshot::archive_memory(&memory::default_root(), &staging)? {
            let object = memory_key(key_id.as_deref(), &archive.hash);
            m.memory = Some(MemoryEntry {
                hash: archive.hash.clone(),
                size: archive.size,
                embed_model: cfg.embed.model.clone(),
                dimensions: cfg.embed.dimensions,
            });
            let present = remote
                .list(&object)
                .context("could not list existing memory snapshots")?
                .into_iter()
                .any(|o| o.key == object);
            if present {
                stats.deduped += 1;
            } else {
                stats.bytes += upload_archive(remote, key, &archive, &object, &staging)
                    .context("could not upload the memory snapshot")?;
                stats.uploaded += 1;
            }
        }

        if cfg.backup.include_index {
            if let Some(archive) = snapshot::archive_index(&Config::db_path(), &staging)? {
                let (documents, chunks) = index_counts(cfg);
                let object = index_key(key_id.as_deref(), &archive.hash);
                m.index = Some(IndexEntry {
                    hash: archive.hash.clone(),
                    size: archive.size,
                    embed_model: cfg.embed.model.clone(),
                    dimensions: cfg.embed.dimensions,
                    chunk_tokens: cfg.embed.chunk_tokens,
                    documents,
                    chunks,
                });
                if present_index.contains(&object) {
                    stats.deduped += 1;
                } else {
                    stats.bytes += upload_archive(remote, key, &archive, &object, &staging)
                        .context("could not upload the index snapshot")?;
                    stats.uploaded += 1;
                }
            }
        }

        if let Some(previous) = remote
            .get_bytes(Manifest::latest_key())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<LatestPointer>(&bytes).ok())
        {
            m.name_after(&previous.generation);
        }
        let generation = m.generation_key();
        remote
            .put_bytes(&generation, &manifest::encode(&m, key)?)
            .context("could not upload the manifest")?;
        remote
            .put_bytes(
                Manifest::latest_key(),
                &serde_json::to_vec_pretty(&LatestPointer {
                    generation: generation.clone(),
                })?,
            )
            .context("could not update the latest pointer")?;

        stats.generation = generation;
        Ok(stats)
    })();

    let _ = std::fs::remove_dir_all(&staging);
    result
}

fn upload_archive(
    remote: &dyn Remote,
    key: Option<&Key>,
    archive: &snapshot::Archive,
    object: &str,
    staging: &Path,
) -> Result<u64> {
    let upload = staging.join("upload.sealed");
    match key {
        Some(k) => {
            let mut src = std::fs::File::open(&archive.path)?;
            let mut dst = std::fs::File::create(&upload)?;
            crypto::seal_stream(k, &archive.hash, &mut src, &mut dst)?;
        }
        None => std::fs::rename(&archive.path, &upload)?,
    }
    let bytes = std::fs::metadata(&upload)?.len();
    remote.put_file(object, &upload)?;
    let _ = std::fs::remove_file(&upload);
    Ok(bytes)
}

fn index_counts(cfg: &Config) -> (usize, usize) {
    match IndexReader::open(&Config::db_path(), cfg.embed.dimensions) {
        Ok(s) => (
            s.count_documents().unwrap_or(0) as usize,
            s.count_chunks().unwrap_or(0) as usize,
        ),
        Err(_) => (0, 0),
    }
}
