use crate::shared::domain::project_rules::{MemoryScope, SliceConfig};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const REPO_FILE: &str = ".rhebok/project.toml";

pub const LEGACY_REPO_FILE: &str = ".br8n/project.toml";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoProjectFile {
    pub name: String,
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub memories: MemoryScope,
    #[serde(default)]
    pub imports: Vec<String>,
    #[serde(default)]
    pub slices: BTreeMap<String, SliceConfig>,
}

pub(crate) fn repo_root(file: &Path) -> PathBuf {
    file.parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_default()
}
