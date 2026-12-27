use crate::contexts::backup::crypto::{self, Key};
use crate::contexts::backup::infrastructure::generation::{
    generations_newer_than, resolve_generation,
};
use crate::contexts::backup::manifest::{
    self, blob_key, index_key, memory_key, IndexEntry, ManifestOverrides, MemoryEntry,
};
use crate::contexts::backup::remote::Remote;
use crate::contexts::backup::snapshot;
use crate::contexts::memory;
use crate::shared::domain::config::{Config, EmbedConfig};
use crate::shared::infrastructure::index_lock::IndexLock;
use crate::shared::infrastructure::index_paths::IndexPaths;
use crate::shared::infrastructure::{files, sha256};
use anyhow::{anyhow, bail, Context, Result};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct RestoreOptions {
    pub generation: Option<String>,
    pub index: bool,
    pub dry_run: bool,
    pub force: bool,
    pub memories: bool,
    pub allow_unauthenticated_manifest: bool,
    pub allow_unencrypted_manifest: bool,
}

impl RestoreOptions {
    fn manifest_overrides(&self) -> ManifestOverrides {
        ManifestOverrides {
            untagged: self.allow_unauthenticated_manifest,
            unencrypted: self.allow_unencrypted_manifest,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum MemoryOutcome {
    #[default]
    NotInBackup,
    Restored,
    Replaced {
        previous: PathBuf,
    },
    KeptLocal,
    Incompatible(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RestoreStats {
    pub generation: String,
    pub created_at: String,
    pub host: String,
    pub newer_generations: usize,
    pub files: usize,
    pub index_restored: bool,
    pub memory: MemoryOutcome,
    pub skipped_existing: usize,
}

struct RestoredFile {
    dest: PathBuf,
    bytes: Vec<u8>,
    mode: u32,
}

fn embed_in_effect_after(cfg: &Config, pending: &[RestoredFile]) -> EmbedConfig {
    let restored_config = pending
        .iter()
        .find(|f| f.dest == Config::config_path())
        .map(|f| toml::from_str::<Config>(&String::from_utf8_lossy(&f.bytes)).unwrap_or_default());
    match restored_config {
        Some(restored) => restored.embed,
        None => cfg.embed.clone(),
    }
}

fn preserved_store_dir(root: &Path) -> PathBuf {
    root.join(format!(
        "db.before-restore-{}",
        chrono::Utc::now().format("%Y%m%dT%H%M%SZ")
    ))
}

pub fn restore(
    cfg: &Config,
    remote: &dyn Remote,
    key: Option<&Key>,
    opts: &RestoreOptions,
) -> Result<RestoreStats> {
    let generation = resolve_generation(remote, opts.generation.as_deref())?;
    let raw = remote
        .get_bytes(&generation)
        .with_context(|| format!("no such generation: {generation}"))?;
    let m = manifest::decode_authenticated(&raw, key, opts.manifest_overrides())?;
    m.check_generation(&generation)?;

    if opts.index {
        m.check_index_compat(cfg)?;
    }
    let sealing_key = m.encryption.as_ref().and(key);
    let key_id = m.encryption.as_ref().map(|e| e.key_id.as_str());

    let mut stats = RestoreStats {
        newer_generations: match opts.generation {
            Some(_) => 0,
            None => generations_newer_than(remote, &generation)?,
        },
        generation,
        created_at: m.created_at.clone(),
        host: m.host.clone(),
        ..RestoreStats::default()
    };
    let mut pending = Vec::new();
    for entry in &m.files {
        let dest = config_destination(&entry.path)?;
        if dest.exists() && !opts.force {
            stats.skipped_existing += 1;
            continue;
        }
        let stored = remote
            .get_bytes(&blob_key(key_id, &entry.hash))
            .with_context(|| format!("the backup is missing the blob for {}", entry.path))?;
        let bytes = match sealing_key {
            Some(k) => crypto::open_bytes(k, &entry.hash, &stored)
                .with_context(|| format!("could not decrypt {}", entry.path))?,
            None => stored,
        };
        if hex::encode(Sha256::digest(&bytes)) != entry.hash {
            bail!(
                "the restored bytes of {} do not match the hash its manifest records",
                entry.path
            );
        }
        pending.push(RestoredFile {
            dest,
            bytes,
            mode: entry.mode,
        });
    }

    let memory_root = memory::default_root();
    let live_memory = memory::store_dir(&memory_root);
    let has_local_memories = memory::MemoryReader::at(&memory_root).has_a_store();
    let mut memory = None;
    stats.memory = match &m.memory {
        None => MemoryOutcome::NotInBackup,
        Some(_) if has_local_memories && !opts.memories => MemoryOutcome::KeptLocal,
        Some(entry) => match entry.incompatibility(&embed_in_effect_after(cfg, &pending)) {
            Some(reason) => MemoryOutcome::Incompatible(reason),
            None => {
                memory = Some(fetch_memory(
                    remote,
                    sealing_key,
                    key_id,
                    entry,
                    &memory_root,
                )?);
                if has_local_memories {
                    MemoryOutcome::Replaced {
                        previous: preserved_store_dir(&memory_root),
                    }
                } else {
                    MemoryOutcome::Restored
                }
            }
        },
    };

    stats.files = pending.len();
    if !opts.dry_run {
        let memory_lock = match &memory {
            Some(_) => Some(
                memory::acquire_lock(&memory_root)
                    .context("could not take the memory store's lock to restore it")?,
            ),
            None => None,
        };
        for file in &pending {
            write_atomically(&file.dest, &file.bytes, file.mode & 0o777)?;
        }
        if let Some(fetched) = &memory {
            match &stats.memory {
                MemoryOutcome::Replaced { previous } => {
                    std::fs::rename(&live_memory, previous).with_context(|| {
                        format!(
                            "could not set the local memory store aside at {}; it was not \
                             replaced",
                            previous.display()
                        )
                    })?;
                    fetched.publish(&memory_root).with_context(|| {
                        format!(
                            "the local memory store was set aside at {} and is intact there",
                            previous.display()
                        )
                    })?;
                }
                _ => fetched.publish(&memory_root)?,
            }
        }
        drop(memory_lock);
    }
    drop(memory);

    if opts.index && !opts.dry_run {
        if let Some(ix) = &m.index {
            restore_index(remote, sealing_key, key_id, ix)?;
            stats.index_restored = true;
        }
    }

    Ok(stats)
}

const RESTORABLE_CONFIG_FILES: [&str; 2] = ["config.toml", "golden.toml"];

fn config_destination(rel: &str) -> Result<PathBuf> {
    let name = rel
        .strip_prefix("config/")
        .filter(|name| RESTORABLE_CONFIG_FILES.contains(name))
        .ok_or_else(|| anyhow!("refusing to restore {rel:?}: not a file this backup writes"))?;
    Ok(Config::config_path().with_file_name(name))
}

struct FetchedMemory {
    work: PathBuf,
}

impl FetchedMemory {
    fn store(&self) -> PathBuf {
        self.work.join("unpacked").join(snapshot::MEMORY_STORE_DIR)
    }

    fn pack(&self) -> PathBuf {
        self.work.join("unpacked").join(snapshot::MEMORY_PACK_DIR)
    }

    fn publish(&self, root: &Path) -> Result<()> {
        files::publish_shadow(&memory::store_dir(root), &self.store())
            .context("could not swap the restored memory store into place")?;
        let live_pack = memory::pack_dir(root);
        if self.pack().exists() {
            files::publish_shadow(&live_pack, &self.pack())
                .context("could not swap the restored memory pack into place")?;
        } else {
            let _ = std::fs::remove_dir_all(&live_pack);
        }
        Ok(())
    }
}

impl Drop for FetchedMemory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.work);
    }
}

fn fetch_memory(
    remote: &dyn Remote,
    key: Option<&Key>,
    key_id: Option<&str>,
    entry: &MemoryEntry,
    root: &Path,
) -> Result<FetchedMemory> {
    let fetched = FetchedMemory {
        work: IndexPaths::of(root).restore_staging(),
    };
    let _ = std::fs::remove_dir_all(&fetched.work);
    std::fs::create_dir_all(&fetched.work)
        .context("could not create a memory restore staging directory")?;
    let downloaded = fetched.work.join("memory.download");
    remote
        .get_file(&memory_key(key_id, &entry.hash), &downloaded)
        .context("the backup is missing its memory snapshot")?;
    let archive = fetched.work.join("memory.tar.gz");
    match key {
        Some(k) => {
            let mut src = std::fs::File::open(&downloaded)?;
            let mut dst = std::fs::File::create(&archive)?;
            crypto::open_stream(k, &entry.hash, &mut src, &mut dst)
                .context("could not decrypt the memory snapshot")?;
        }
        None => std::fs::rename(&downloaded, &archive)?,
    }
    if sha256_of_file(&archive)? != entry.hash {
        bail!("the downloaded memory snapshot does not match the hash its manifest records");
    }
    snapshot::unpack_index(&archive, &fetched.work.join("unpacked"))?;
    if !fetched.store().is_dir() {
        bail!("the memory snapshot holds no memory store");
    }
    Ok(fetched)
}

fn write_atomically(dest: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let name = dest.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dest.with_file_name(format!(".{name}.rhebok-restore-tmp"));
    let written = (|| -> Result<()> {
        std::fs::write(&tmp, bytes)?;
        set_mode(&tmp, mode)?;
        std::fs::rename(&tmp, dest)?;
        Ok(())
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written.with_context(|| format!("could not restore {}", dest.display()))
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

fn restore_index(
    remote: &dyn Remote,
    key: Option<&Key>,
    key_id: Option<&str>,
    ix: &IndexEntry,
) -> Result<()> {
    let db = Config::db_path();
    let work = IndexPaths::of(&db).restore_staging();
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).context("could not create a restore staging directory")?;

    let result = (|| -> Result<()> {
        let downloaded = work.join("index.download");
        remote
            .get_file(&index_key(key_id, &ix.hash), &downloaded)
            .context(
                "this generation's index snapshot is no longer on the remote. Restore without `--index` and rebuild with `rhebok index --reindex`.",
            )?;
        let archive = work.join("index.tar.gz");
        match key {
            Some(k) => {
                let mut src = std::fs::File::open(&downloaded)?;
                let mut dst = std::fs::File::create(&archive)?;
                crypto::open_stream(k, &ix.hash, &mut src, &mut dst)
                    .context("could not decrypt the index snapshot")?;
            }
            None => std::fs::rename(&downloaded, &archive)?,
        }
        if sha256_of_file(&archive)? != ix.hash {
            bail!("the downloaded index snapshot does not match the hash its manifest records");
        }
        let unpacked = work.join("db");
        snapshot::unpack_index(&archive, &unpacked)?;

        let _lock = IndexLock::acquire(&db).ok_or_else(|| {
            anyhow!("`rhebok index` is running; wait for it to finish before restoring the index")
        })?;
        files::publish_shadow(&db, &unpacked)?;
        let _ = std::fs::remove_file(IndexPaths::of(&db).stamps());
        Ok(())
    })();

    let _ = std::fs::remove_dir_all(&work);
    result
}

fn sha256_of_file(path: &Path) -> Result<String> {
    Ok(sha256::hex_of_file(path)?)
}
