use crate::contexts::agents::claude::ClaudeCli;
use crate::contexts::agents::{plugin, register};
use crate::contexts::embedding::choice;
use crate::contexts::installation::infrastructure::advice::servers_left_on_the_previous_binary;
use crate::contexts::installation::infrastructure::place_binary::{
    link_onto_path, place_binary, prove_placed_binary, require_the_linked_keg,
    retire_self_installed_binary,
};
use crate::contexts::installation::{app, local, ollama, restart};
use crate::contexts::settings::edit;
use crate::shared::domain::config;
use crate::shared::infrastructure::install_paths::Paths;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub struct InstallOpts {
    pub exe: PathBuf,
    pub version: String,
    pub config_path: PathBuf,
    pub claude: ClaudeCli,
    pub yes: bool,
    pub quiet: bool,
    pub ollama_url: String,
    pub models: ollama::OllamaModels,
    pub embed: Option<&'static choice::EmbedChoice>,
    pub embed_backend: Option<config::EmbedBackend>,
    pub confirm: fn(&str, bool) -> bool,
    pub pull: fn(&str, &str) -> Result<()>,
    pub app: Option<app::AppOpts>,
}

#[derive(Debug, Default)]
pub struct InstallReport {
    pub lines: Vec<String>,
    pub warnings: Vec<String>,
}

pub const STARTER_CONFIG: &str = "\
# Directories and files to index. Without at least one entry there is nothing
# to search but your Claude Code session transcripts.
sources = [
    # \"~/notes\",
    # \"~/Documents/papers\",
]

# Session history from ~/.claude/projects is indexed by default, and so is
# Codex's from $CODEX_HOME/sessions (~/.codex/sessions). The first switch
# turns off both; the second only Codex's.
# index_transcripts = false
# index_codex_sessions = false
";

pub fn install(paths: &Paths, opts: &InstallOpts) -> Result<InstallReport> {
    let mut r = InstallReport::default();

    if paths.homebrew.is_some() {
        require_the_linked_keg(paths, &opts.exe)?;
        r.lines
            .push(format!("binary:   Homebrew's, at {}", paths.bin.display()));
    } else if place_binary(paths, &opts.exe)? {
        r.lines
            .push(format!("binary:   placed at {}", paths.bin.display()));
        r.warnings.extend(servers_left_on_the_previous_binary(
            &restart::running_mcp_servers(&paths.bin),
        ));
    } else {
        r.lines
            .push(format!("binary:   already at {}", paths.bin.display()));
    }

    if paths.plugin.exists() {
        std::fs::remove_dir_all(&paths.plugin)
            .with_context(|| format!("remove {}", paths.plugin.display()))?;
    }
    plugin::write(&paths.plugin, &opts.version, &paths.bin)
        .with_context(|| format!("write the plugin to {}", paths.plugin.display()))?;
    r.lines.push(format!(
        "plugin:   written ({}) at {}",
        opts.version,
        paths.plugin.display()
    ));

    if let Some(prefix) = &paths.homebrew {
        retire_self_installed_binary(paths, &mut r);
        r.lines.push(format!(
            "link:     Homebrew puts rhebok on PATH from {}",
            prefix.join("bin").display()
        ));
    } else {
        link_onto_path(paths, opts.quiet, &mut r);
    }

    let local = opts.embed_backend == Some(config::EmbedBackend::Local);
    let embed = if local {
        Some(&choice::GEMMA)
    } else {
        opts.embed
    };
    let fresh = !opts.config_path.is_file();
    if !fresh {
        r.lines
            .push(format!("config:   kept {}", opts.config_path.display()));
    } else {
        if let Some(parent) = opts.config_path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        let starter = match embed {
            Some(choice) if choice.model != choice::QWEN3.model => {
                format!("{STARTER_CONFIG}{}", choice.starter_block())
            }
            _ => STARTER_CONFIG.to_string(),
        };
        match std::fs::write(&opts.config_path, starter) {
            Ok(()) => r.lines.push(format!(
                "config:   wrote a starter at {}",
                opts.config_path.display()
            )),
            Err(e) => r.warnings.push(format!(
                "could not write {}: {e}",
                opts.config_path.display()
            )),
        }
    }

    let mut chosen_ok = true;
    let mut chosen_warnings = Vec::new();
    if let Some(choice) = embed {
        let mut chosen = InstallReport::default();
        chosen_ok = choose_embed_model(&opts.config_path, choice, local, &mut chosen);
        if !local {
            r.lines.extend(chosen.lines);
        }
        chosen_warnings = chosen.warnings.clone();
        r.warnings.extend(chosen.warnings);
    }
    let mut local_not_switched_on = None;
    match opts.embed_backend {
        Some(config::EmbedBackend::Local) if !chosen_ok => {
            local_not_switched_on =
                Some(local::not_switched_on(&opts.config_path, &chosen_warnings));
        }
        Some(config::EmbedBackend::Local) => {
            let mut switched = InstallReport::default();
            let on = local::write_config(&opts.config_path, &mut switched);
            r.lines.extend(switched.lines);
            if on {
                r.lines.push(local::indexing_line(
                    &opts.ollama_url,
                    config::Config::load_from(&opts.config_path)
                        .embed
                        .index_backend,
                ));
            } else {
                let mut all = chosen_warnings.clone();
                all.extend(switched.warnings.iter().cloned());
                local_not_switched_on = Some(local::not_switched_on(&opts.config_path, &all));
            }
            r.warnings.extend(switched.warnings);
        }
        Some(config::EmbedBackend::Ollama) => local::switch_to_ollama(&opts.config_path, &mut r),
        None => {}
    }

    let registered = register(paths, &opts.claude);
    r.lines.extend(registered.lines);
    r.warnings.extend(registered.warnings);

    if !local && !opts.models.is_empty() {
        let (lines, warnings) = ollama::preflight(
            &opts.ollama_url,
            &opts.models,
            &ollama::Consent {
                yes: opts.yes,
                quiet: opts.quiet,
                confirm: opts.confirm,
            },
            opts.pull,
        );
        r.lines.extend(lines);
        r.warnings.extend(warnings);
    }

    prove_placed_binary(paths, &opts.version)?;
    r.lines.push(format!(
        "check:    {} --version reports {}",
        paths.bin.display(),
        opts.version
    ));
    if let Some(app) = &opts.app {
        let placed = app::install_app(paths, app);
        r.lines.extend(placed.lines);
        r.warnings.extend(placed.warnings);
    }
    match local_not_switched_on {
        Some(e) => Err(e),
        None => Ok(r),
    }
}

pub(crate) fn choose_embed_model(
    config_path: &Path,
    choice: &choice::EmbedChoice,
    with_local_backend: bool,
    r: &mut InstallReport,
) -> bool {
    let chosen = format!(
        "embed:    {} ({}), hook gate {}, MCP gate {}",
        choice.label, choice.model, choice.hook_threshold, choice.mcp_threshold
    );
    let cfg = config::Config::load_from(config_path);
    let current = cfg.embed.model;
    if current == choice.model {
        let (hook, mcp) = (cfg.hook.threshold, cfg.mcp.threshold);
        if hook == choice.hook_threshold as f32 && mcp == choice.mcp_threshold as f32 {
            r.lines.push(chosen);
        } else {
            r.lines.push(format!(
                "embed:    {} ({}), hook gate {hook} and MCP gate {mcp} from {}; \
                 the preset is {} and {}",
                choice.label,
                choice.model,
                config_path.display(),
                choice.hook_threshold,
                choice.mcp_threshold
            ));
        }
        return true;
    }
    let mut patch = choice.patch();
    if with_local_backend {
        patch
            .set
            .push(("embed.backend".into(), toml_edit::value("local")));
    }
    match edit::update(config_path, None, &patch) {
        Ok(edit::Outcome::Written { .. }) => {
            r.lines.push(chosen);
            r.warnings.push(format!(
                "the embedding model changed from {current} to {}; run `rhebok index --reindex` \
                 to embed everything again, because the existing index cannot be searched with it",
                choice.model
            ));
            true
        }
        Ok(edit::Outcome::Invalid(errors)) => {
            r.warnings.push(format!(
                "could not set the embedding model in {}: {}",
                config_path.display(),
                errors
                    .iter()
                    .map(|e| e.to_string())
                    .collect::<Vec<_>>()
                    .join("; ")
            ));
            false
        }
        Ok(edit::Outcome::Conflict { .. }) => false,
        Err(e) => {
            r.warnings.push(format!(
                "could not set the embedding model in {}: {e:#}",
                config_path.display()
            ));
            false
        }
    }
}
