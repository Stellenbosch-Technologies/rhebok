use crate::shared::domain::config;
use crate::shared::domain::project_rules::ProjectConfig;
use crate::shared::domain::repo_project::repo_root;
use crate::shared::infrastructure::pack;
use crate::shared::infrastructure::project_trust::{is_trusted_in, read_trust, trust_store_path};
use crate::shared::infrastructure::repo_project_file::read_repo_file;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub fn all_projects(cfg: &config::Config) -> BTreeMap<String, ProjectConfig> {
    all_projects_with(cfg, &trust_store_path())
}

pub fn all_projects_with(cfg: &config::Config, trust: &Path) -> BTreeMap<String, ProjectConfig> {
    let mut all = cfg.projects.clone();
    for file in read_trust(trust).keys().map(PathBuf::from) {
        if !is_trusted_in(trust, &file) {
            continue;
        }
        let Ok(repo) = read_repo_file(&file) else {
            continue;
        };
        all.entry(repo.name.clone()).or_insert(ProjectConfig {
            roots: vec![repo_root(&file)],
            include: repo.include,
            exclude: repo.exclude,
            memories: repo.memories,
            imports: repo.imports,
            slices: repo.slices,
        });
    }
    all
}

pub fn scope_definitions(cfg: &config::Config) -> Vec<pack::scope::Definition> {
    pack::scope::definitions(&all_projects(cfg))
}
