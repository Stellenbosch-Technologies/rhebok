use crate::contexts::installation::update;
use crate::interfaces::hook::session_start::log_line;
use crate::shared::domain::config::Config;
use crate::shared::infrastructure::install_paths;
use crate::shared::infrastructure::log_file::open_log_for_append;

pub fn update_notice(
    check: Option<&update::UpdateCheck>,
    updating: bool,
    installed: &str,
) -> Option<String> {
    if updating {
        return None;
    }
    let newer = check?.available_against(installed)?;
    Some(format!(
        "rhebok {newer} is available (you have {installed}). Run `rhebok update`, or press Update in `rhebok dashboard`."
    ))
}

pub(super) fn session_update_check(
    cfg: &Config,
    paths: &install_paths::Paths,
    log: &std::path::Path,
) -> Option<String> {
    use crate::contexts::installation::update::{
        check_decision, CheckDecision, Status, UpdateCheck,
    };
    if !paths.plugin.is_dir() {
        log_line(
            log,
            "rhebok: SessionStart update check skipped — not installed (no plugin directory)",
        );
        return None;
    }
    let cached = UpdateCheck::read(&paths.update_json);
    match check_decision(cached.as_ref(), update::now(), cfg.update.check) {
        CheckDecision::Skip(why) => log_line(
            log,
            &format!("rhebok: SessionStart update check skipped — {why}"),
        ),
        CheckDecision::Check => {
            let sink = || {
                open_log_for_append(log)
                    .map(std::process::Stdio::from)
                    .unwrap_or_else(|_| std::process::Stdio::null())
            };
            let spawned = std::env::current_exe().and_then(|exe| {
                std::process::Command::new(exe)
                    .args(["update", "--check", "--quiet"])
                    .stdout(sink())
                    .stderr(sink())
                    .spawn()
            });
            match spawned {
                Ok(child) => log_line(
                    log,
                    &format!(
                        "rhebok: SessionStart checking for a newer release — pid {}",
                        child.id()
                    ),
                ),
                Err(e) => log_line(
                    log,
                    &format!("rhebok: SessionStart could not start the update check — {e}"),
                ),
            }
        }
    }
    let updating = Status::running(&paths.update_status).is_some();
    update_notice(cached.as_ref(), updating, env!("CARGO_PKG_VERSION"))
}
