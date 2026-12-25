use crate::contexts::projects::domain::project::{repo_root, Origin, Project, Resolution};
use crate::contexts::projects::infrastructure::repo_file::{find_repo_file, read_repo_file};
use crate::contexts::projects::infrastructure::trust::{
    is_trusted_in, read_trust, trust_store_path,
};
use crate::shared::domain::config;
use crate::shared::domain::project_rules::ProjectConfig;
use crate::shared::infrastructure::pack;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub fn resolve(cfg: &config::Config, cwd: &Path) -> Resolution {
    resolve_with(cfg, cwd, &trust_store_path())
}

pub fn resolve_with(cfg: &config::Config, cwd: &Path, trust: &Path) -> Resolution {
    let mut best: Option<(usize, Project)> = None;
    for (name, rules) in &cfg.projects {
        for root in &rules.roots {
            let root = config::Config::expand_tilde_path(root);
            if cwd.starts_with(&root) {
                let depth = root.components().count();
                if best.as_ref().is_none_or(|(d, _)| depth > *d) {
                    best = Some((
                        depth,
                        Project {
                            name: name.clone(),
                            root,
                            origin: Origin::Config,
                            rules: rules.clone(),
                        },
                    ));
                }
            }
        }
    }
    let mut untrusted = None;
    if let Some(file) = find_repo_file(cwd) {
        if !is_trusted_in(trust, &file) {
            untrusted = Some(file);
        } else if let Some(repo) = read_repo_file(&file)
            .ok()
            .filter(|r| !cfg.projects.contains_key(&r.name))
        {
            let root = repo_root(&file);
            let depth = root.components().count();
            if best.as_ref().is_none_or(|(d, _)| depth > *d) {
                best = Some((
                    depth,
                    Project {
                        name: repo.name.clone(),
                        root,
                        origin: Origin::Repo(file),
                        rules: ProjectConfig {
                            roots: Vec::new(),
                            include: repo.include,
                            exclude: repo.exclude,
                            memories: repo.memories,
                            imports: repo.imports,
                            slices: repo.slices,
                        },
                    },
                ));
            }
        }
    }
    Resolution {
        project: best.map(|(_, p)| p),
        untrusted,
    }
}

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
