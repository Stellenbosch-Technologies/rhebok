use crate::contexts::projects::domain::project::Project;
use crate::contexts::projects::infrastructure::resolve_project::{all_projects, scope_definitions};
use crate::contexts::projects::infrastructure::slices::read_slice;
use crate::shared::domain::config;

pub const IMPORT_WARNING: usize = 5;

pub const MOUNT_WARNING: usize = 2;

pub fn import_lines(cfg: &config::Config, project: &Project) -> Vec<String> {
    let defs = scope_definitions(cfg);
    project
        .rules
        .imports
        .iter()
        .map(|name| {
            if let Some(mount) = cfg.mounts.get(name) {
                let dir = config::Config::expand_tilde_path(&mount.path);
                match read_slice(&dir) {
                    Ok(slice) => format!(
                        "imports {name}: mounted from {} ({} documents)",
                        dir.display(),
                        slice.documents
                    ),
                    Err(e) => format!("imports {name}: mount unusable ({e:#})"),
                }
            } else if defs.iter().any(|d| &d.name == name) {
                format!("imports {name}: a local slice")
            } else {
                format!("imports {name}: names nothing, so it is ignored")
            }
        })
        .collect()
}

pub fn import_warnings(cfg: &config::Config) -> Vec<String> {
    let mut out = Vec::new();
    for (name, project) in all_projects(cfg) {
        let mounts = project
            .imports
            .iter()
            .filter(|i| cfg.mounts.contains_key(*i))
            .count();
        let local = project.imports.len() - mounts;
        if local > IMPORT_WARNING {
            out.push(format!(
                "project {name} imports {local} local slices; each is one more list merged on \
                 every prompt in it (more than {IMPORT_WARNING} is worth a second look)"
            ));
        }
        if mounts > MOUNT_WARNING {
            out.push(format!(
                "project {name} imports {mounts} mounts; each is another pack opened and \
                 searched on every prompt in it (more than {MOUNT_WARNING} slows the hook)"
            ));
        }
    }
    out
}
