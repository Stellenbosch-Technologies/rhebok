use crate::contexts::projects::domain::project::validate_repo;
use crate::shared::domain::repo_project::REPO_FILE;
use crate::shared::infrastructure::project_trust::{file_hash, read_trust, trust_key};
use crate::shared::infrastructure::repo_project_file::{read_repo_file, repo_file_in};
use anyhow::Result;
use std::path::{Path, PathBuf};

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
