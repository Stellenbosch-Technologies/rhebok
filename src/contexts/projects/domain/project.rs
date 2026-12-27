use crate::shared::domain::config;
use crate::shared::domain::project_rules::{
    validate_rules, MemoryScope, ProjectConfig, SliceConfig,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const REPO_FILE: &str = ".rhebok/project.toml";

pub const LEGACY_REPO_FILE: &str = ".br8n/project.toml";

pub const REPO_KEYS: &[&str] = &[
    "name", "include", "exclude", "memories", "imports", "slices",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SliceManifest {
    pub name: String,
    pub exported_at: i64,
    pub documents: usize,
    pub chunks: usize,
    pub transcripts_left_out: usize,
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Config,
    Repo(PathBuf),
}

#[derive(Debug, Clone)]
pub struct Project {
    pub name: String,
    pub root: PathBuf,
    pub origin: Origin,
    pub rules: ProjectConfig,
}

#[derive(Debug, Clone, Default)]
pub struct Resolution {
    pub project: Option<Project>,
    pub untrusted: Option<PathBuf>,
}

impl Resolution {
    pub fn name(&self) -> Option<&str> {
        self.project.as_ref().map(|p| p.name.as_str())
    }
}

pub fn validate_repo(repo: &RepoProjectFile) -> std::result::Result<(), Vec<String>> {
    let mut errors = Vec::new();
    if repo.name.trim().is_empty() {
        errors.push("name: a project file must name its project".to_string());
    }
    errors.extend(validate_rules("", &repo.include, &repo.exclude));
    for (slice, rules) in &repo.slices {
        errors.extend(validate_rules(
            &format!("slices.{slice}"),
            &rules.include,
            &rules.exclude,
        ));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

pub fn describe(resolution: &Resolution, cwd: &Path) -> String {
    let mut out = match &resolution.project {
        None => format!("none for {}\n", cwd.display()),
        Some(p) => match &p.origin {
            Origin::Config => format!(
                "{} for {} (config.toml, root {})\n",
                p.name,
                cwd.display(),
                p.root.display()
            ),
            Origin::Repo(file) => format!(
                "{} for {} (trusted {})\n",
                p.name,
                cwd.display(),
                file.display()
            ),
        },
    };
    if let Some(file) = &resolution.untrusted {
        out.push_str(&format!(
            "{} is not trusted, so it is ignored; review it, then run `rhebok project trust {}`\n",
            file.display(),
            repo_root(file).display()
        ));
    }
    out
}

fn project_roots(project: &Project) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = project
        .rules
        .roots
        .iter()
        .map(|r| config::Config::expand_tilde_path(r))
        .collect();
    if !project.root.as_os_str().is_empty() {
        roots.push(project.root.clone());
    }
    roots
}

pub fn memory_applies(
    memory_project: Option<&str>,
    cwd: Option<&Path>,
    active: Option<&Project>,
) -> bool {
    let scope = active.map_or(MemoryScope::Both, |p| p.rules.memories);
    let global = memory_project.is_none();
    let path = memory_project.map(Path::new);
    let local = matches!((path, cwd), (Some(p), Some(c)) if c.starts_with(p));
    let in_project = match (memory_project, active) {
        (Some(saved), Some(project)) => {
            saved == project.name
                || project_roots(project)
                    .iter()
                    .any(|root| Path::new(saved).starts_with(root))
        }
        _ => false,
    };
    match scope {
        MemoryScope::Both => global || in_project || local,
        MemoryScope::Project => in_project || local,
        MemoryScope::Global => global,
    }
}

#[derive(Debug, Clone, Default)]
pub struct MemoryFilter {
    pub cwd: Option<PathBuf>,
    pub project: Option<Project>,
}

impl MemoryFilter {
    pub fn admits(&self, memory_project: Option<&str>) -> bool {
        memory_applies(memory_project, self.cwd.as_deref(), self.project.as_ref())
    }
}

pub(crate) fn is_transcript(uri: &str) -> bool {
    uri.starts_with("claude-session://") || uri.starts_with("codex-session://")
}

pub(crate) fn repo_root(file: &Path) -> PathBuf {
    file.parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_default()
}
