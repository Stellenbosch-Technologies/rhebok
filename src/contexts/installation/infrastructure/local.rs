use crate::contexts::embedding::choice::GEMMA;
use crate::contexts::embedding::local_model::files::{self, FileSpec};
use crate::contexts::embedding::local_model::socket;
use crate::contexts::embedding::source::ModelSource;
use crate::contexts::embedding::{
    ollama, onnx, LOCAL_GEMMA_ONLY, LOCAL_REMOTE_CONFLICT, NO_LOCAL_EMBED_BUILD,
};
use crate::contexts::installation::install::{self, InstallReport};
use crate::contexts::settings::edit::{update, Outcome};
use crate::shared::domain::config::{Config, EmbedBackend, IndexBackend};
use crate::shared::domain::config_patch::Patch;
use crate::shared::domain::field_error;
use anyhow::{bail, Context, Result};
use std::io::Write;
use std::path::Path;
use toml_edit::value;

pub const RUNTIME_NEEDED: &str = onnx::RUNTIME_NEEDED;
pub const GEMMA_ONLY: &str = "--embed-backend local runs EmbeddingGemma-2 only; leave out --embed-model or pass --embed-model gemma";
pub const INDEXES_WITH_OLLAMA: &str =
    "indexing will use Ollama while it is running (index_backend = \"auto\")";
pub const INDEXES_ON_CPU: &str =
    "indexing will run on this computer's CPU; keyword search is ready first, vectors follow";

pub fn check(
    remote: bool,
    asked: Option<&ModelSource>,
    socket: &Path,
    runtime: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if !cfg!(feature = "local-embed") {
        bail!(NO_LOCAL_EMBED_BUILD);
    }
    let gemma_or_unasked = match asked {
        None => true,
        Some(ModelSource::Preset(choice)) => choice.model == GEMMA.model,
        Some(_) => false,
    };
    if !gemma_or_unasked {
        bail!(GEMMA_ONLY);
    }
    if remote {
        bail!(LOCAL_REMOTE_CONFLICT);
    }
    if !socket::fits(socket) {
        bail!(socket::SOCKET_PATH_TOO_LONG);
    }
    runtime().context(RUNTIME_NEEDED)
}

pub fn runtime_ready(explicit: Option<&Path>) -> Result<()> {
    if onnx::locate_runtime(explicit).is_none() {
        bail!("no ONNX Runtime library was found");
    }
    load_runtime()
}

#[cfg(feature = "onnx")]
fn load_runtime() -> Result<()> {
    onnx::ensure_loaded().map_err(anyhow::Error::from)
}

#[cfg(not(feature = "onnx"))]
fn load_runtime() -> Result<()> {
    bail!(NO_LOCAL_EMBED_BUILD)
}

pub fn fetch_model(
    base: &str,
    dir: &Path,
    files: &[FileSpec],
    out: &mut dyn Write,
) -> Result<String> {
    let root = files::root_url(base, files::REPO, files::REVISION);
    fetch_files(GEMMA.label, &root, dir, files, out)
}

pub(super) fn fetch_files(
    label: &str,
    root: &str,
    dir: &Path,
    files: &[FileSpec],
    out: &mut dyn Write,
) -> Result<String> {
    if files::verify_against(dir, files).is_ok() {
        return Ok(format!(
            "model:    {} files already in {}, verified",
            label,
            dir.display()
        ));
    }
    let mut shown: Option<(String, u64)> = None;
    files::download_all(
        root,
        dir,
        files,
        files::STALL_LIMIT,
        &mut |name, got, total| {
            let step = match total {
                Some(total) if total > 0 => got.saturating_mul(10) / total,
                _ => got / 100_000_000,
            };
            if shown.as_ref() != Some(&(name.to_string(), step)) {
                let _ = writeln!(out, "{}", progress_line(name, got, total));
                shown = Some((name.to_string(), step));
            }
        },
    )?;
    files::verify_against(dir, files)?;
    Ok(format!(
        "model:    downloaded {} to {}, verified",
        label,
        dir.display()
    ))
}

pub fn progress_line(name: &str, got: u64, total: Option<u64>) -> String {
    let (unit, label) = match total.unwrap_or(got) {
        n if n >= 10_000_000 => (1_000_000, "MB"),
        n if n >= 10_000 => (1_000, "KB"),
        _ => (1, "bytes"),
    };
    let amount = |n: u64| (n + unit / 2) / unit;
    match total {
        Some(total) => format!("{name} {} / {} {label}", amount(got), amount(total)),
        None => format!("{name} {} {label}", amount(got)),
    }
}

fn configured_line(cfg: &Config) -> String {
    format!(
        "embed:    local, {} ({}) on this computer's CPU, hook gate {}, MCP gate {}",
        GEMMA.label, GEMMA.model, cfg.hook.threshold, cfg.mcp.threshold
    )
}

fn joined(errors: &[field_error::FieldError]) -> String {
    errors
        .iter()
        .map(|e| e.to_string())
        .collect::<Vec<_>>()
        .join("; ")
}

pub fn write_config(config_path: &Path, r: &mut InstallReport) -> bool {
    let cfg = Config::load_from(config_path);
    if cfg.embed.backend == EmbedBackend::Local && cfg.embed.model == GEMMA.model {
        r.lines.push(configured_line(&cfg));
        return true;
    }
    let patch = Patch {
        set: vec![("embed.backend".into(), value("local"))],
        unset: Vec::new(),
    };
    match update(config_path, None, &patch) {
        Ok(Outcome::Written { .. }) => {
            r.lines
                .push(configured_line(&Config::load_from(config_path)));
            true
        }
        Ok(Outcome::Invalid(errors)) => {
            r.warnings.push(format!(
                "could not set the local embedding backend in {}: {}",
                config_path.display(),
                joined(&errors)
            ));
            false
        }
        Ok(Outcome::Conflict { .. }) => false,
        Err(e) => {
            r.warnings.push(format!(
                "could not set the local embedding backend in {}: {e:#}",
                config_path.display()
            ));
            false
        }
    }
}

pub fn not_switched_on(config_path: &Path, warnings: &[String]) -> anyhow::Error {
    anyhow::anyhow!(
        "local embedding was not switched on: {}",
        if warnings.is_empty() {
            format!(
                "{} changed while it was being written",
                config_path.display()
            )
        } else {
            warnings.join("; ")
        }
    )
}

pub fn switch_to_ollama(config_path: &Path, r: &mut InstallReport) {
    if Config::load_from(config_path).embed.backend != EmbedBackend::Local {
        return;
    }
    let patch = Patch {
        set: Vec::new(),
        unset: vec!["embed.backend".into()],
    };
    match update(config_path, None, &patch) {
        Ok(Outcome::Written { .. }) => r
            .lines
            .push("embed:    Ollama embeds again; the local backend is off".to_string()),
        Ok(Outcome::Invalid(errors)) => r.warnings.push(format!(
            "could not turn the local embedding backend off in {}: {}",
            config_path.display(),
            joined(&errors)
        )),
        Ok(Outcome::Conflict { .. }) => {}
        Err(e) => r.warnings.push(format!(
            "could not turn the local embedding backend off in {}: {e:#}",
            config_path.display()
        )),
    }
}

pub fn resolved_model(config_path: &Path) -> Result<Option<String>> {
    let text = match std::fs::read_to_string(config_path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("read {}", config_path.display())),
    };
    text.parse::<toml::Table>()
        .with_context(|| format!("{} does not parse", config_path.display()))?;
    Ok(Some(Config::load_from(config_path).embed.model))
}

pub fn refuse_another_model(config_path: &Path) -> Result<()> {
    match resolved_model(config_path)? {
        Some(model) if model != GEMMA.model => bail!(LOCAL_GEMMA_ONLY),
        _ => Ok(()),
    }
}

pub fn set_up(
    config_path: &Path,
    remote: bool,
    socket: &Path,
    runtime: impl FnOnce() -> Result<()>,
    fetch: impl FnOnce(&mut dyn Write) -> Result<String>,
    out: &mut dyn Write,
) -> Result<InstallReport> {
    check(remote, None, socket, || Ok(()))?;
    refuse_another_model(config_path)?;
    runtime().context(RUNTIME_NEEDED)?;
    let mut r = InstallReport {
        lines: vec![fetch(out)?],
        warnings: Vec::new(),
    };
    if !config_path.is_file() {
        if let Some(parent) = config_path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create {}", parent.display()))?;
        }
        std::fs::write(
            config_path,
            format!("{}{}", install::STARTER_CONFIG, GEMMA.starter_block()),
        )
        .with_context(|| format!("write {}", config_path.display()))?;
    }
    let mut chosen = InstallReport::default();
    let chosen_ok = install::choose_embed_model(config_path, &GEMMA, true, &mut chosen);
    r.warnings.extend(chosen.warnings);
    if !chosen_ok || !write_config(config_path, &mut r) {
        return Err(not_switched_on(config_path, &r.warnings));
    }
    let cfg = Config::load_from(config_path);
    r.lines.push(indexing_line(
        &cfg.embed.ollama_url,
        cfg.embed.index_backend,
    ));
    Ok(r)
}

pub fn indexing_line(ollama_url: &str, index_backend: IndexBackend) -> String {
    let ollama_has_the_model = index_backend != IndexBackend::Local
        && matches!(
            ollama::probe(ollama_url, &[GEMMA.model.to_string()]),
            ollama::OllamaState::Reachable { missing } if missing.is_empty()
        );
    let line = if ollama_has_the_model {
        INDEXES_WITH_OLLAMA
    } else {
        INDEXES_ON_CPU
    };
    format!("index:    {line}")
}
