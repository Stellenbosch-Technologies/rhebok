use crate::contexts::agents::claude::ClaudeCli;
use crate::contexts::agents::unregister;
use crate::contexts::installation::{app, reranker};
use crate::shared::infrastructure::index_lock::IndexLock;
use crate::shared::infrastructure::install_paths::Paths;
use anyhow::{bail, Context, Result};
use std::path::PathBuf;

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
    if IndexLock::is_held(&paths.db) {
        bail!("an index is running; wait for it to finish (`rhebok status` shows progress), then run `rhebok uninstall` again");
    }
    if opts.purge && !opts.yes && !(opts.confirm)("remove the index and the config as well?", false)
    {
        bail!("purge declined; nothing was removed");
    }
    let mut r = UninstallReport::default();

    let unregistered = unregister(paths, &opts.claude);
    r.lines.extend(unregistered.lines);
    r.warnings.extend(unregistered.warnings);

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

    match reranker::stop_servers(&paths.db) {
        Ok(stopped) => r.lines.extend(
            stopped
                .iter()
                .map(|pid| format!("stopped the reranker (pid {pid})")),
        ),
        Err(e) => r.warnings.push(format!("{e:#}")),
    }

    let app = app::uninstall_app(paths);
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
