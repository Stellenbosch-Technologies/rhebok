use crate::contexts::agents::{install_checks, AgentEnv};
use crate::contexts::installation::embed_setup;
use crate::contexts::installation::install::{fix_for, Fix};
use crate::contexts::settings::{check, edit};
use crate::shared::domain::config::Config;
use crate::shared::domain::field_error;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, serde::Serialize)]
pub struct InstallCheckView {
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
    pub fix: Option<Fix>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct InstallConfig {
    pub path: PathBuf,
    pub errors: Vec<field_error::FieldError>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct EmbedView {
    pub backend: &'static str,
    pub url: Option<String>,
    pub model: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct InstallView {
    pub root: PathBuf,
    pub binary: PathBuf,
    pub exe: PathBuf,
    pub checks: Vec<InstallCheckView>,
    pub config: InstallConfig,
    pub embed: EmbedView,
}

pub fn show_installation(config_path: &Path, env: &AgentEnv, cli: &Path) -> InstallView {
    let claude = env.claude.available();
    let checks = install_checks(&env.paths, &env.claude, &env.version, cli)
        .into_iter()
        .map(|c| {
            let fix = fix_for(&c, cli, claude);
            InstallCheckView {
                name: c.name,
                ok: c.ok,
                detail: c.detail,
                fix,
            }
        })
        .collect();
    let errors = edit::read_document(config_path)
        .ok()
        .flatten()
        .map(|text| check::check(&text))
        .unwrap_or_default();
    let cfg = Config::load_from(config_path);
    let (backend, url, model) = embed_setup::embed_target(&cfg);
    InstallView {
        root: env.paths.root.clone(),
        binary: env.paths.bin.clone(),
        exe: cli.to_path_buf(),
        checks,
        config: InstallConfig {
            path: config_path.to_path_buf(),
            errors,
        },
        embed: EmbedView {
            backend,
            url,
            model,
        },
    }
}
