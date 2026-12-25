use crate::contexts::projects::domain::project::{validate_repo, REPO_FILE};
use crate::contexts::projects::infrastructure::repo_file::{read_repo_file, repo_file_in};
use crate::shared::domain::config;
use anyhow::{Context as _, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub fn trust_store_path() -> PathBuf {
    config::Config::db_path().with_file_name("trust.json")
}

fn file_hash(file: &Path) -> Result<String> {
    let bytes = std::fs::read(file).with_context(|| format!("read {}", file.display()))?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

pub(crate) fn read_trust(store: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(store)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn trust_key(file: &Path) -> String {
    std::fs::canonicalize(file)
        .unwrap_or_else(|_| file.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

pub fn is_trusted_in(store: &Path, file: &Path) -> bool {
    let Ok(hash) = file_hash(file) else {
        return false;
    };
    read_trust(store).get(&trust_key(file)) == Some(&hash)
}

pub fn trust_in(store: &Path, target: &Path) -> Result<PathBuf> {
    let file = if target.is_dir() {
        repo_file_in(target).unwrap_or_else(|| target.join(REPO_FILE))
    } else {
        target.to_path_buf()
    };
    let repo = read_repo_file(&file)?;
    validate_repo(&repo).map_err(|errors| anyhow::anyhow!(errors.join("; ")))?;
    let mut all = read_trust(store);
    all.insert(trust_key(&file), file_hash(&file)?);
    if let Some(parent) = store.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = store.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&all)?)?;
    std::fs::rename(&tmp, store)?;
    Ok(file)
}
