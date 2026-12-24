use super::claude::ClaudeCli;
use super::plugin;
use crate::setup::plugin::PLUGIN_ID;
use crate::shared::infrastructure::install_paths::Paths;
use anyhow::{anyhow, bail, Context, Result};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub struct InstallOpts {
    pub exe: PathBuf,
    pub version: String,
    pub config_path: PathBuf,
    pub claude: ClaudeCli,
    pub yes: bool,
    pub quiet: bool,
    pub ollama_url: String,
    pub models: super::ollama::OllamaModels,
    pub embed: Option<&'static crate::embed::choice::EmbedChoice>,
    pub embed_backend: Option<crate::config::EmbedBackend>,
    pub confirm: fn(&str, bool) -> bool,
    pub pull: fn(&str, &str) -> Result<()>,
    pub app: Option<super::app::AppOpts>,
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

pub const MARKETPLACE: &str = "rhebok";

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
            &crate::restart::running_mcp_servers(&paths.bin),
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

    let local = opts.embed_backend == Some(crate::config::EmbedBackend::Local);
    let embed = if local {
        Some(&crate::embed::choice::GEMMA)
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
            Some(choice) if choice.model != crate::embed::choice::QWEN3.model => {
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
        Some(crate::config::EmbedBackend::Local) if !chosen_ok => {
            local_not_switched_on = Some(super::local::not_switched_on(
                &opts.config_path,
                &chosen_warnings,
            ));
        }
        Some(crate::config::EmbedBackend::Local) => {
            let mut switched = InstallReport::default();
            let on = super::local::write_config(&opts.config_path, &mut switched);
            r.lines.extend(switched.lines);
            if on {
                r.lines.push(super::local::indexing_line(
                    &opts.ollama_url,
                    crate::config::Config::load_from(&opts.config_path)
                        .embed
                        .index_backend,
                ));
            } else {
                let mut all = chosen_warnings.clone();
                all.extend(switched.warnings.iter().cloned());
                local_not_switched_on =
                    Some(super::local::not_switched_on(&opts.config_path, &all));
            }
            r.warnings.extend(switched.warnings);
        }
        Some(crate::config::EmbedBackend::Ollama) => {
            super::local::switch_to_ollama(&opts.config_path, &mut r)
        }
        None => {}
    }

    register(paths, &opts.claude, &mut r);

    if !local && !opts.models.is_empty() {
        let (lines, warnings) = super::ollama::preflight(
            &opts.ollama_url,
            &opts.models,
            &super::ollama::Consent {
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
        let placed = super::app::install_app(paths, app);
        r.lines.extend(placed.lines);
        r.warnings.extend(placed.warnings);
    }
    match local_not_switched_on {
        Some(e) => Err(e),
        None => Ok(r),
    }
}

pub(super) fn choose_embed_model(
    config_path: &Path,
    choice: &crate::embed::choice::EmbedChoice,
    with_local_backend: bool,
    r: &mut InstallReport,
) -> bool {
    let chosen = format!(
        "embed:    {} ({}), hook gate {}, MCP gate {}",
        choice.label, choice.model, choice.hook_threshold, choice.mcp_threshold
    );
    let cfg = crate::config::Config::load_from(config_path);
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
    match crate::config::edit::update(config_path, None, &patch) {
        Ok(crate::config::edit::Outcome::Written { .. }) => {
            r.lines.push(chosen);
            r.warnings.push(format!(
                "the embedding model changed from {current} to {}; run `rhebok index --reindex` \
                 to embed everything again, because the existing index cannot be searched with it",
                choice.model
            ));
            true
        }
        Ok(crate::config::edit::Outcome::Invalid(errors)) => {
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
        Ok(crate::config::edit::Outcome::Conflict { .. }) => false,
        Err(e) => {
            r.warnings.push(format!(
                "could not set the embedding model in {}: {e:#}",
                config_path.display()
            ));
            false
        }
    }
}

fn require_the_linked_keg(paths: &Paths, exe: &Path) -> Result<()> {
    let running = exe
        .canonicalize()
        .with_context(|| format!("resolve {}", exe.display()))?;
    match paths.bin.canonicalize() {
        Ok(linked) if linked == running => Ok(()),
        Ok(linked) => bail!(
            "this rhebok is {}, but Homebrew links {} to {}; run `\"{}\" install` instead",
            running.display(),
            paths.bin.display(),
            linked.display(),
            paths.bin.display()
        ),
        Err(e) => bail!(
            "{} does not resolve ({e}); run `brew reinstall rhebok`, then install again",
            paths.bin.display()
        ),
    }
}

fn link_onto_path(paths: &Paths, quiet: bool, r: &mut InstallReport) {
    match link_binary(paths) {
        Ok(Some(link)) => {
            r.lines.push(format!("link:     {}", link.display()));
            if let Some(hint) = path_hint(&link) {
                match paths.shell.as_ref().filter(|_| !quiet) {
                    Some(shell) => put_on_path(shell, &link, hint, r),
                    None => r.warnings.push(hint),
                }
            }
        }
        Ok(None) => r.warnings.push(format!(
            "no directory to link `rhebok` into ({}); add {} to PATH yourself",
            paths
                .link_dirs
                .iter()
                .map(|d| d.display().to_string())
                .collect::<Vec<_>>()
                .join(", "),
            paths.bin.parent().unwrap_or(&paths.root).display()
        )),
        Err(e) => r
            .warnings
            .push(format!("could not link `rhebok` onto PATH: {e:#}")),
    }
}

fn put_on_path(
    shell: &crate::shared::infrastructure::shell_path::ShellProfile,
    link: &Path,
    hint: String,
    r: &mut InstallReport,
) {
    let Some(dir) = link.parent() else {
        r.warnings.push(hint);
        return;
    };
    let export = format!("export PATH=\"{}:$PATH\"", dir.display());
    match shell.add(dir) {
        Ok(written) if !written.is_empty() => r.lines.push(format!(
            "path:     added {} to PATH in {}; open a new terminal to use `rhebok`, or run: {export}",
            dir.display(),
            written
                .iter()
                .map(|f| f.display().to_string())
                .collect::<Vec<_>>()
                .join(" and ")
        )),
        Ok(_) => r.lines.push(format!(
            "path:     {} already puts {} on PATH; open a new terminal to use `rhebok`, or run: {export}",
            shell
                .files()
                .iter()
                .map(|f| f.display().to_string())
                .collect::<Vec<_>>()
                .join(" and "),
            dir.display()
        )),
        Err(e) => r.warnings.push(format!("{hint}\n    ({e:#})")),
    }
}

fn retire_self_installed_binary(paths: &Paths, r: &mut InstallReport) {
    let own_dir = paths.root.join("bin");
    let own = own_dir.join("rhebok");
    for dir in &paths.link_dirs {
        let link = dir.join("rhebok");
        if std::fs::read_link(&link).is_ok_and(|target| target == own)
            && std::fs::remove_file(&link).is_ok()
        {
            r.lines
                .push(format!("link:     removed {}", link.display()));
        }
    }
    if own.is_file() {
        match std::fs::remove_file(&own) {
            Ok(()) => r.lines.push(format!(
                "binary:   removed {}, the copy from before Homebrew installed rhebok",
                own.display()
            )),
            Err(e) => {
                r.warnings
                    .push(format!("could not remove {}: {e}", own.display()));
                return;
            }
        }
    }
    let _ = std::fs::remove_dir(&own_dir);
}

pub fn servers_left_on_the_previous_binary(pids: &[u32]) -> Option<String> {
    let listed = pids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let (servers, they, each) = match pids.len() {
        0 => return None,
        1 => (
            format!("1 running `rhebok mcp` server (pid {listed})"),
            "it was not stopped and still runs",
            "its agent",
        ),
        n => (
            format!("{n} running `rhebok mcp` servers (pids {listed})"),
            "they were not stopped and still run",
            "each agent",
        ),
    };
    Some(format!(
        "{servers} started before this install: {they} the previous binary. To load this \
         one, reconnect the rhebok MCP server from {each} or start a new agent session"
    ))
}

pub fn place_binary(paths: &Paths, exe: &Path) -> Result<bool> {
    if let (Ok(a), Ok(b)) = (exe.canonicalize(), paths.bin.canonicalize()) {
        if a == b {
            return Ok(false);
        }
    }
    std::fs::create_dir_all(&paths.tmp)
        .with_context(|| format!("create {}", paths.tmp.display()))?;
    if let Some(bin_dir) = paths.bin.parent() {
        std::fs::create_dir_all(bin_dir)
            .with_context(|| format!("create {}", bin_dir.display()))?;
    }
    let staged = paths.tmp.join(format!("rhebok-{}", std::process::id()));
    std::fs::copy(exe, &staged)
        .with_context(|| format!("copy {} to {}", exe.display(), staged.display()))?;
    std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))
        .with_context(|| format!("set permissions on {}", staged.display()))?;
    match std::fs::remove_file(&paths.bin) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(anyhow!("unlink {}: {e}", paths.bin.display())),
    }
    std::fs::rename(&staged, &paths.bin)
        .with_context(|| format!("rename {} to {}", staged.display(), paths.bin.display()))?;
    Ok(true)
}

pub fn link_binary(paths: &Paths) -> Result<Option<PathBuf>> {
    for dir in &paths.link_dirs {
        let is_usr_local = dir == Path::new("/usr/local/bin");
        if !dir.is_dir() {
            if is_usr_local {
                continue;
            }
            if std::fs::create_dir_all(dir).is_err() {
                continue;
            }
        }
        let link = dir.join("rhebok");
        if let Ok(target) = std::fs::read_link(&link) {
            if target == paths.bin {
                return Ok(Some(link));
            }
        }
        if link.symlink_metadata().is_ok() && std::fs::remove_file(&link).is_err() {
            continue;
        }
        match std::os::unix::fs::symlink(&paths.bin, &link) {
            Ok(()) => return Ok(Some(link)),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => continue,
            Err(e) => {
                return Err(anyhow!(
                    "symlink {} -> {}: {e}",
                    link.display(),
                    paths.bin.display()
                ))
            }
        }
    }
    Ok(None)
}

pub fn next_steps(config: &Path, warnings: usize) -> String {
    let opening = match warnings {
        0 => "Installed. Two things left, and only you can do them:".to_string(),
        1 => "Installed, but read the line marked ! above: it names something that is not \
              set up yet. Then two things are left, and only you can do them:"
            .to_string(),
        n => format!(
            "Installed, but read the {n} lines marked ! above: they name what is not set up \
             yet. Then two things are left, and only you can do them:"
        ),
    };
    format!(
        "\n{opening}\n\n  1. add your notes to  sources  in {}\n  2. run  rhebok index\n\nThen restart Claude Code so the plugin loads.",
        config.display()
    )
}

pub fn path_hint(link: &Path) -> Option<String> {
    let dir = link.parent()?;
    let on_path = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d == dir))
        .unwrap_or(false);
    (!on_path).then(|| {
        format!(
            "{} is not on PATH; add this to your shell profile:\n    export PATH=\"{}:$PATH\"",
            dir.display(),
            dir.display()
        )
    })
}

pub fn connect_claude_code(paths: &Paths, cli: &ClaudeCli) -> Result<Vec<String>> {
    let mut r = InstallReport::default();
    register(paths, cli, &mut r);
    if r.warnings.is_empty() {
        Ok(r.lines)
    } else {
        Err(anyhow!(r.warnings.join("; ")))
    }
}

pub fn disconnect_claude_code(paths: &Paths, cli: &ClaudeCli) -> Result<Vec<String>> {
    let mut r = UninstallReport::default();
    unregister(paths, cli, &mut r);
    if r.warnings.is_empty() {
        Ok(r.lines)
    } else {
        Err(anyhow!(r.warnings.join("; ")))
    }
}

fn register(paths: &Paths, cli: &ClaudeCli, r: &mut InstallReport) {
    if !cli.available() {
        r.warnings.push(
            "Claude Code was not found on PATH, in ~/.local/bin, in ~/.claude/local or in \
             Homebrew's bin folder, so the plugin is not registered with it. Install Claude Code \
             (https://claude.com/claude-code), then run `rhebok install` again."
                .to_string(),
        );
        return;
    }
    let markets = match cli.marketplaces() {
        Ok(m) => m,
        Err(e) => {
            r.warnings.push(format!("{e:#}"));
            return;
        }
    };
    let wanted = paths.plugin.clone();
    let add_cmd = format!("claude plugin marketplace add \"{}\"", wanted.display());
    match markets.iter().find(|m| m.name == MARKETPLACE) {
        Some(m) if m.path.as_deref() == Some(wanted.as_path()) => {
            r.lines
                .push(format!("market:   rhebok -> {}", wanted.display()));
        }
        Some(m) => {
            let old = m
                .path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| m.source.clone());
            if let Err(e) = cli
                .marketplace_remove(MARKETPLACE)
                .and_then(|_| cli.marketplace_add(&wanted))
            {
                r.warnings.push(format!(
                    "{e:#}; run by hand: claude plugin marketplace remove rhebok && {add_cmd}"
                ));
                return;
            }
            r.lines.push(format!(
                "market:   rhebok re-pointed from {old} to {}",
                wanted.display()
            ));
        }
        None => {
            if let Err(e) = cli.marketplace_add(&wanted) {
                r.warnings.push(format!("{e:#}; run by hand: {add_cmd}"));
                return;
            }
            r.lines
                .push(format!("market:   rhebok -> {}", wanted.display()));
        }
    }
    let plugins = match cli.plugins() {
        Ok(p) => p,
        Err(e) => {
            r.warnings.push(format!("{e:#}"));
            return;
        }
    };
    let installed = plugins.iter().any(|p| p.id == PLUGIN_ID);
    let result = if installed {
        cli.plugin_update(PLUGIN_ID)
    } else {
        cli.plugin_install(PLUGIN_ID)
    };
    match result {
        Ok(()) => r.lines.push(format!(
            "plugin:   {PLUGIN_ID} {}",
            if installed { "updated" } else { "installed" }
        )),
        Err(e) => {
            r.warnings.push(format!(
                "{e:#}; run by hand: claude plugin {} {PLUGIN_ID}",
                if installed { "update" } else { "install" }
            ));
            return;
        }
    }
    for other in plugins
        .iter()
        .filter(|p| is_rhebok(&p.id) && p.id != PLUGIN_ID)
    {
        match cli.plugin_uninstall(&other.id) {
            Ok(()) => r.lines.push(format!(
                "plugin:   removed {}, which would run rhebok's hooks a second time",
                other.id
            )),
            Err(e) => r.warnings.push(format!(
                "{e:#}; {} runs rhebok's hooks a second time, so remove it by hand: claude plugin uninstall {}",
                other.id, other.id
            )),
        }
    }
}

fn is_rhebok(plugin_id: &str) -> bool {
    plugin_id.split_once('@').map(|(name, _)| name) == Some("rhebok")
}

pub struct UninstallOpts {
    pub purge: bool,
    pub yes: bool,
    pub claude: ClaudeCli,
    pub config_path: PathBuf,
    pub confirm: fn(&str, bool) -> bool,
}

#[derive(Debug, Default)]
pub struct UninstallReport {
    pub lines: Vec<String>,
    pub warnings: Vec<String>,
    pub kept: Vec<PathBuf>,
}

pub fn uninstall(paths: &Paths, opts: &UninstallOpts) -> Result<UninstallReport> {
    if crate::index::IndexLock::is_held(&paths.db) {
        bail!("an index is running; wait for it to finish (`rhebok status` shows progress), then run `rhebok uninstall` again");
    }
    if opts.purge && !opts.yes && !(opts.confirm)("remove the index and the config as well?", false)
    {
        bail!("purge declined; nothing was removed");
    }
    let mut r = UninstallReport::default();

    unregister(paths, &opts.claude, &mut r);

    if paths.claude_cache.exists() {
        match std::fs::remove_dir_all(&paths.claude_cache) {
            Ok(()) => r
                .lines
                .push(format!("removed {}", paths.claude_cache.display())),
            Err(e) => r.warnings.push(format!(
                "could not remove {}: {e}",
                paths.claude_cache.display()
            )),
        }
    }

    for dir in &paths.link_dirs {
        let link = dir.join("rhebok");
        if std::fs::read_link(&link)
            .map(|t| t == paths.bin)
            .unwrap_or(false)
        {
            match std::fs::remove_file(&link) {
                Ok(()) => r.lines.push(format!("removed {}", link.display())),
                Err(e) => r
                    .warnings
                    .push(format!("could not remove {}: {e}", link.display())),
            }
        }
    }

    if let Some(shell) = &paths.shell {
        for (file, result) in shell.remove() {
            match result {
                Ok(()) => r.lines.push(format!(
                    "removed rhebok's PATH line from {}",
                    file.display()
                )),
                Err(e) => r.warnings.push(format!("{e:#}")),
            }
        }
    }

    if paths.homebrew.is_some() {
        r.warnings.push(
            "Homebrew installed the rhebok program itself; finish with `brew uninstall rhebok`"
                .to_string(),
        );
    }

    let app = super::app::uninstall_app(paths);
    r.lines.extend(app.lines);
    r.warnings.extend(app.warnings);

    if opts.purge {
        std::fs::remove_dir_all(&paths.root)
            .with_context(|| format!("remove {}", paths.root.display()))?;
        r.lines.push(format!("removed {}", paths.root.display()));
        if opts.config_path.exists() && !opts.config_path.starts_with(&paths.root) {
            let victim = match opts.config_path.parent() {
                Some(p) if p.file_name().map(|n| n == "rhebok").unwrap_or(false) => p.to_path_buf(),
                _ => opts.config_path.clone(),
            };
            let res = if victim.is_dir() {
                std::fs::remove_dir_all(&victim)
            } else {
                std::fs::remove_file(&victim)
            };
            match res {
                Ok(()) => r.lines.push(format!("removed {}", victim.display())),
                Err(e) => r
                    .warnings
                    .push(format!("could not remove {}: {e}", victim.display())),
            }
        }
        return Ok(r);
    }

    let own_bin_dir = paths
        .homebrew
        .is_none()
        .then(|| paths.bin.parent().unwrap_or(&paths.root).to_path_buf());
    for p in own_bin_dir
        .into_iter()
        .chain([paths.plugin.clone(), paths.tmp.clone()])
    {
        if p.exists() {
            match std::fs::remove_dir_all(&p) {
                Ok(()) => r.lines.push(format!("removed {}", p.display())),
                Err(e) => r
                    .warnings
                    .push(format!("could not remove {}: {e}", p.display())),
            }
        }
    }
    for p in [
        &paths.update_json,
        &paths.update_status,
        &paths.update_status.with_extension("lock"),
    ] {
        let _ = std::fs::remove_file(p);
    }
    for kept in [opts.config_path.clone(), paths.db.clone()] {
        if kept.exists() {
            r.kept.push(kept);
        }
    }
    Ok(r)
}

fn unregister(paths: &Paths, cli: &ClaudeCli, r: &mut UninstallReport) {
    if !cli.available() {
        r.warnings.push(
            "the `claude` command was not found; the plugin registration was left as it is"
                .to_string(),
        );
        return;
    }
    match cli.plugins() {
        Ok(plugins) => {
            for id in plugins.iter().map(|p| &p.id).filter(|id| is_rhebok(id)) {
                match cli.plugin_uninstall(id) {
                    Ok(()) => r.lines.push(format!("unregistered {id}")),
                    Err(e) => r
                        .warnings
                        .push(format!("{e:#}; run by hand: claude plugin uninstall {id}")),
                }
            }
        }
        Err(e) => r.warnings.push(format!("{e:#}")),
    }
    match cli.marketplaces() {
        Ok(m) => {
            if let Some(m) = m.iter().find(|m| m.name == MARKETPLACE) {
                let ours = match &m.path {
                    Some(p) => (p == &paths.plugin) || p.join("scripts/bootstrap.sh").is_file(),
                    None => false,
                };
                if ours {
                    match cli.marketplace_remove(MARKETPLACE) {
                        Ok(()) => r.lines.push(format!("removed marketplace {MARKETPLACE}")),
                        Err(e) => r.warnings.push(format!(
                            "{e:#}; run by hand: claude plugin marketplace remove {MARKETPLACE}"
                        )),
                    }
                } else {
                    r.warnings.push(format!(
                        "a marketplace named {MARKETPLACE} points at {}, which this install did not create; left alone",
                        m.path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| m.source.clone())
                    ));
                }
            }
        }
        Err(e) => r.warnings.push(format!("{e:#}")),
    }
}

#[derive(Debug, serde::Serialize)]
pub struct InstallCheck {
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Fix {
    Connect { agent: &'static str },
    Command { command: String },
    Manual { text: String },
}

pub fn fix_for(check: &InstallCheck, exe: &Path, claude_available: bool) -> Option<Fix> {
    if check.ok {
        return None;
    }
    Some(match check.name {
        "plugin" | "marketplace" | "registration" if claude_available => Fix::Connect {
            agent: super::agents::AgentId::ClaudeCode.as_str(),
        },
        "claude" => Fix::Manual {
            text: "install Claude Code (https://claude.com/claude-code), then connect it here"
                .to_string(),
        },
        _ => Fix::Command {
            command: format!("\"{}\" install", exe.display()),
        },
    })
}

pub fn install_checks(
    paths: &Paths,
    cli: &ClaudeCli,
    installed: &str,
    exe: &Path,
) -> Vec<InstallCheck> {
    let mut out = Vec::new();
    let same = match (exe.canonicalize(), paths.bin.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    out.push(InstallCheck {
        name: "binary",
        ok: same,
        detail: if same {
            paths.bin.display().to_string()
        } else {
            format!(
                "this binary is {}, not {}",
                exe.display(),
                paths.bin.display()
            )
        },
    });

    let manifest = paths.plugin.join(".claude-plugin/plugin.json");
    let plugin_version = std::fs::read_to_string(&manifest)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v["version"].as_str().map(str::to_string));
    out.push(match plugin_version.as_deref() {
        Some(v) if v == installed => InstallCheck {
            name: "plugin",
            ok: true,
            detail: format!("{} ({v})", paths.plugin.display()),
        },
        Some(v) => InstallCheck {
            name: "plugin",
            ok: false,
            detail: format!("plugin files are {v}, binary is {installed}"),
        },
        None => InstallCheck {
            name: "plugin",
            ok: false,
            detail: format!("no plugin files at {}", paths.plugin.display()),
        },
    });

    if cli.available() {
        let market_ok = cli
            .marketplaces()
            .map(|m| {
                m.iter().any(|m| {
                    m.name == MARKETPLACE && m.path.as_deref() == Some(paths.plugin.as_path())
                })
            })
            .unwrap_or(false);
        out.push(InstallCheck {
            name: "marketplace",
            ok: market_ok,
            detail: if market_ok {
                "rhebok -> plugin directory".into()
            } else {
                "no marketplace `rhebok` pointing at the plugin directory".into()
            },
        });
        let plugins = cli.plugins().unwrap_or_default();
        let ours = plugins.iter().any(|p| p.id == PLUGIN_ID);
        let others: Vec<&str> = plugins
            .iter()
            .map(|p| p.id.as_str())
            .filter(|id| is_rhebok(id) && *id != PLUGIN_ID)
            .collect();
        out.push(InstallCheck {
            name: "registration",
            ok: ours && others.is_empty(),
            detail: match (ours, others.is_empty()) {
                (true, true) => PLUGIN_ID.into(),
                (true, false) => format!(
                    "{} is installed as well, so rhebok's hooks run twice",
                    others.join(", ")
                ),
                (false, true) => format!("{PLUGIN_ID} is not installed in Claude Code"),
                (false, false) => format!(
                    "{} is installed instead of {PLUGIN_ID}, the plugin this binary keeps in step with itself",
                    others.join(", ")
                ),
            },
        });
    } else {
        out.push(InstallCheck {
            name: "claude",
            ok: false,
            detail: "Claude Code was not found on PATH, in ~/.local/bin, in ~/.claude/local or in \
                     Homebrew's bin folder"
                .into(),
        });
    }

    let on_path = std::env::var_os("PATH")
        .map(|p| {
            std::env::split_paths(&p)
                .map(|d| d.join("rhebok"))
                .find(|c| c.exists())
        })
        .unwrap_or(None);
    let path_ok = on_path
        .as_ref()
        .and_then(|c| c.canonicalize().ok())
        .zip(paths.bin.canonicalize().ok())
        .map(|(a, b)| a == b)
        .unwrap_or(false);
    out.push(InstallCheck {
        name: "path",
        ok: path_ok,
        detail: match on_path {
            Some(c) if path_ok => c.display().to_string(),
            Some(c) => format!(
                "`rhebok` on PATH is {}, not {}",
                c.display(),
                paths.bin.display()
            ),
            None => "`rhebok` is not on PATH".into(),
        },
    });
    out
}

pub fn prove_placed_binary(paths: &Paths, version: &str) -> Result<()> {
    let out = std::process::Command::new(&paths.bin)
        .arg("--version")
        .output()
        .with_context(|| format!("{} will not execute on this machine", paths.bin.display()))?;
    let got = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let want = format!("rhebok {version}");
    if !out.status.success() || got != want {
        bail!(
            "{} reports `{}`, expected `{}`{}",
            paths.bin.display(),
            got,
            want,
            if out.status.success() {
                ""
            } else {
                " (and exited non-zero)"
            }
        );
    }
    Ok(())
}
