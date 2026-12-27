use crate::contexts::projects::domain::project::{RepoProjectFile, LEGACY_REPO_FILE, REPO_FILE};
use anyhow::{Context as _, Result};
use std::path::{Path, PathBuf};

pub fn find_repo_file(cwd: &Path) -> Option<PathBuf> {
    cwd.ancestors().find_map(repo_file_in)
}

pub(crate) fn repo_file_in(dir: &Path) -> Option<PathBuf> {
    [REPO_FILE, LEGACY_REPO_FILE]
        .iter()
        .map(|name| dir.join(name))
        .find(|file| file.is_file())
}

pub fn read_repo_file(file: &Path) -> Result<RepoProjectFile> {
    let text = std::fs::read_to_string(file).with_context(|| format!("read {}", file.display()))?;
    toml::from_str(&text).with_context(|| format!("parse {}", file.display()))
}
