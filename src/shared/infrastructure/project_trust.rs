use crate::shared::domain::config;
use anyhow::{Context as _, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub fn trust_store_path() -> PathBuf {
    config::Config::db_path().with_file_name("trust.json")
}

pub(crate) fn file_hash(file: &Path) -> Result<String> {
    let bytes = std::fs::read(file).with_context(|| format!("read {}", file.display()))?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

pub(crate) fn read_trust(store: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(store)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub(crate) fn trust_key(file: &Path) -> String {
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
