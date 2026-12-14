use super::DashboardError;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

#[derive(Debug, Clone, serde::Serialize)]
pub struct UpdateStarted {
    pub started: bool,
    pub pid: u32,
}

static UPDATE_RUN: Mutex<Option<UpdateRun>> = Mutex::new(None);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct UpdateRun {
    pid: u32,
    finished: bool,
    code: Option<i32>,
}

fn update_run() -> MutexGuard<'static, Option<UpdateRun>> {
    UPDATE_RUN.lock().unwrap_or_else(|e| e.into_inner())
}

fn spawn_and_reap(mut command: std::process::Command) -> std::io::Result<u32> {
    let mut child = command.spawn()?;
    let pid = child.id();
    *update_run() = Some(UpdateRun {
        pid,
        finished: false,
        code: None,
    });
    std::thread::spawn(move || {
        let code = child.wait().ok().and_then(|s| s.code());
        *update_run() = Some(UpdateRun {
            pid,
            finished: true,
            code,
        });
    });
    Ok(pid)
}

fn exit_code_text(code: Option<i32>) -> String {
    match code {
        Some(code) => format!("exit code {code}"),
        None => "no exit code (killed by a signal)".to_string(),
    }
}

fn settle(mut status: crate::update::Status, log: &Path) -> crate::update::Status {
    let exited = update_run().filter(|r| r.finished && r.pid == status.pid);
    if let (Some(run), false) = (exited, status.done) {
        status.done = true;
        status.ok = Some(false);
        status.message = format!(
            "the update process ended with {} before it finished; see {}",
            exit_code_text(run.code),
            log.display()
        );
    }
    status
}

pub fn start(paths: &crate::setup::Paths, cli: &Path) -> Result<UpdateStarted, DashboardError> {
    if let Some(why) = refusal(paths) {
        return Err(DashboardError::Conflict(why));
    }
    super::install::require_cli(cli)?;
    let log = paths.db.with_extension("log");
    let sink = || {
        crate::hook::open_log_for_append(&log)
            .map(std::process::Stdio::from)
            .unwrap_or_else(|_| std::process::Stdio::null())
    };
    let mut command = std::process::Command::new(cli);
    command
        .args(["update", "--yes", "--quiet"])
        .stdout(sink())
        .stderr(sink());
    let pid = spawn_and_reap(command).map_err(|e| DashboardError::Internal(e.to_string()))?;
    Ok(UpdateStarted { started: true, pid })
}

pub fn status_now(paths: &crate::setup::Paths) -> Option<crate::update::Status> {
    let log = paths.db.with_extension("log");
    crate::update::Status::read(&paths.update_status).map(|s| settle(s, &log))
}

fn running_now(paths: &crate::setup::Paths) -> Option<crate::update::Status> {
    status_now(paths).filter(|s| !s.done && crate::index::pid_is_alive(s.pid))
}

fn refusal(paths: &crate::setup::Paths) -> Option<String> {
    if crate::index::IndexLock::is_held(&paths.db) {
        return Some("an index is running; wait for it to finish".to_string());
    }
    if let Some(s) = running_now(paths) {
        return Some(format!("an update is already running ({})", s.phase));
    }
    None
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct RestartStarted {
    pub started: bool,
    pub pid: u32,
    pub dashboard_pid: u32,
}

pub fn restart(paths: &crate::setup::Paths) -> Result<RestartStarted, DashboardError> {
    if let Some(s) = running_now(paths) {
        return Err(DashboardError::Conflict(format!(
            "an update is running ({}); restart once it finishes",
            s.phase
        )));
    }
    let cli =
        crate::restart::binary(paths).map_err(|e| DashboardError::Internal(format!("{e:#}")))?;
    super::install::require_cli(&cli)?;
    let log = paths.db.with_extension("log");
    let sink = || {
        crate::hook::open_log_for_append(&log)
            .map(std::process::Stdio::from)
            .unwrap_or_else(|_| std::process::Stdio::null())
    };
    let mut command = std::process::Command::new(&cli);
    command
        .arg("restart")
        .stdin(std::process::Stdio::null())
        .stdout(sink())
        .stderr(sink());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let child = command
        .spawn()
        .map_err(|e| DashboardError::Internal(e.to_string()))?;
    Ok(RestartStarted {
        started: true,
        pid: child.id(),
        dashboard_pid: std::process::id(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_child_is_reaped_and_its_exit_code_recorded() {
        let mut command = std::process::Command::new("sh");
        command.args(["-c", "exit 3"]);
        let pid = spawn_and_reap(command).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let run = *update_run();
            if let Some(run) = run.filter(|r| r.pid == pid && r.finished) {
                assert_eq!(run.code, Some(3), "{run:?}");
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "never reaped: {run:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}
