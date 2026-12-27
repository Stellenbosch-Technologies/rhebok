use crate::contexts::projects::{open_mount, Project};
use crate::shared::domain::config::Config;
use crate::shared::infrastructure::pack::Pack;
use crate::shared::infrastructure::project_scopes::scope_definitions;
use anyhow::Result;
use std::sync::Arc;

pub fn scopes_for(cfg: &Config, project: Option<&Project>) -> Result<Vec<(String, String)>> {
    let Some(project) = project else {
        return Ok(Vec::new());
    };
    let defs = scope_definitions(cfg);
    std::iter::once(project.name.clone())
        .chain(
            project
                .rules
                .imports
                .iter()
                .filter(|name| !cfg.mounts.contains_key(*name))
                .cloned(),
        )
        .map(|name| {
            defs.iter()
                .find(|d| d.name == name)
                .map(|d| (name.clone(), d.hash.clone()))
                .ok_or_else(|| anyhow::anyhow!("project scope `{name}` has no definition"))
        })
        .collect()
}

pub fn mounts_for(
    cfg: &Config,
    project: Option<&Project>,
    notes: &mut Vec<String>,
) -> Vec<(String, Arc<Pack>)> {
    let Some(project) = project else {
        return Vec::new();
    };
    project
        .rules
        .imports
        .iter()
        .filter_map(|name| cfg.mounts.get(name).map(|m| (name, m)))
        .filter_map(|(name, mount)| {
            match open_mount(cfg, &Config::expand_tilde_path(&mount.path)) {
                Ok(pack) => Some((name.clone(), Arc::new(pack))),
                Err(e) => {
                    notes.push(format!("rhebok: mount `{name}` skipped — {e:#}"));
                    None
                }
            }
        })
        .collect()
}
