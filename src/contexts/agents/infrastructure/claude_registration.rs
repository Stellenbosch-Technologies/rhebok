use crate::contexts::agents::claude::ClaudeCli;
use crate::contexts::agents::plugin::PLUGIN_ID;
use crate::contexts::agents::AgentsReport;
use crate::shared::infrastructure::install_paths::Paths;
use anyhow::{anyhow, Result};
use std::path::Path;

pub const MARKETPLACE: &str = "rhebok";

#[derive(Debug, serde::Serialize)]
pub struct InstallCheck {
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
}

pub fn connect_claude_code(paths: &Paths, cli: &ClaudeCli) -> Result<Vec<String>> {
    let r = register(paths, cli);
    if r.warnings.is_empty() {
        Ok(r.lines)
    } else {
        Err(anyhow!(r.warnings.join("; ")))
    }
}

pub fn disconnect_claude_code(paths: &Paths, cli: &ClaudeCli) -> Result<Vec<String>> {
    let r = unregister(paths, cli);
    if r.warnings.is_empty() {
        Ok(r.lines)
    } else {
        Err(anyhow!(r.warnings.join("; ")))
    }
}

pub fn register(paths: &Paths, cli: &ClaudeCli) -> AgentsReport {
    let mut r = AgentsReport::default();
    register_into(paths, cli, &mut r);
    r
}

fn register_into(paths: &Paths, cli: &ClaudeCli, r: &mut AgentsReport) {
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

pub fn unregister(paths: &Paths, cli: &ClaudeCli) -> AgentsReport {
    let mut r = AgentsReport::default();
    unregister_into(paths, cli, &mut r);
    r
}

fn unregister_into(paths: &Paths, cli: &ClaudeCli, r: &mut AgentsReport) {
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
