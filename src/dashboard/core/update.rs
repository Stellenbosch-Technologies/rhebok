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
    ended: Option<Ended>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ended {
    at: u64,
    code: Option<i32>,
}

fn update_run() -> MutexGuard<'static, Option<UpdateRun>> {
    UPDATE_RUN.lock().unwrap_or_else(|e| e.into_inner())
}

fn spawn_and_reap(mut command: std::process::Command) -> std::io::Result<u32> {
    let mut child = command.spawn()?;
    let pid = child.id();
    *update_run() = Some(UpdateRun { pid, ended: None });
    std::thread::spawn(move || {
        let code = child.wait().ok().and_then(|s| s.code());
        *update_run() = Some(UpdateRun {
            pid,
            ended: Some(Ended {
                at: crate::update::now(),
                code,
            }),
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

fn settle(
    mut status: crate::update::Status,
    run: Option<UpdateRun>,
    pid_is_alive: bool,
) -> crate::update::Status {
    let crashed_run_that_wrote_it = run
        .filter(|r| r.pid == status.pid)
        .and_then(|r| r.ended)
        .filter(|ended| ended.code != Some(0))
        .filter(|ended| !pid_is_alive || status.started_at <= ended.at);
    if let (Some(ended), false) = (crashed_run_that_wrote_it, status.done) {
        status.done = true;
        status.ok = Some(false);
        status.phase = "failed".to_string();
        status.message = format!(
            "the update process ended with {} before it finished",
            exit_code_text(ended.code)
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
    let run_before_the_read = *update_run();
    crate::update::Status::read(&paths.update_status).map(|s| {
        let alive = crate::index::pid_is_alive(s.pid);
        settle(s, run_before_the_read, alive)
    })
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

    static THE_RUN_SLOT: Mutex<()> = Mutex::new(());

    fn the_run_slot() -> MutexGuard<'static, ()> {
        THE_RUN_SLOT.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn status_now_leaves_a_live_update_alone_when_its_pid_was_a_crashed_runs() {
        let _slot = the_run_slot();
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::setup::Paths::at(dir.path(), Vec::new(), dir.path().join("claude"));
        let live = std::process::id();
        std::fs::write(
            &paths.update_status,
            serde_json::to_string(&downloading(live, 1_001)).unwrap(),
        )
        .unwrap();
        *update_run() = ended(live, 1_000, Some(3));
        let status = status_now(&paths);
        *update_run() = None;
        let status = status.expect("the status file reads back");
        assert!(!status.done, "{status:?}");
        assert_eq!(status.phase, "downloading", "{status:?}");
    }

    #[test]
    fn an_update_child_is_reaped_and_its_exit_code_recorded() {
        let _slot = the_run_slot();
        let mut command = std::process::Command::new("sh");
        command.args(["-c", "exit 3"]);
        let pid = spawn_and_reap(command).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let run = *update_run();
            if let Some(ended) = run.filter(|r| r.pid == pid).and_then(|r| r.ended) {
                assert_eq!(ended.code, Some(3), "{run:?}");
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "never reaped: {run:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn downloading(pid: u32, started_at: u64) -> crate::update::Status {
        crate::update::Status {
            pid,
            started_at,
            from: "0.1.0".to_string(),
            to: Some("0.2.0".to_string()),
            phase: "downloading".to_string(),
            message: "rhebok.tar.gz".to_string(),
            done: false,
            ok: None,
        }
    }

    fn ended(pid: u32, at: u64, code: Option<i32>) -> Option<UpdateRun> {
        Some(UpdateRun {
            pid,
            ended: Some(Ended { at, code }),
        })
    }

    const DEAD: bool = false;
    const ALIVE: bool = true;

    fn assert_failed(settled: &crate::update::Status) {
        assert!(settled.done, "{settled:?}");
        assert_eq!(settled.ok, Some(false), "{settled:?}");
        assert_eq!(settled.phase, "failed", "{settled:?}");
        assert_eq!(
            settled.message,
            "the update process ended with exit code 3 before it finished"
        );
    }

    #[test]
    fn a_run_that_ended_without_finishing_reads_as_failed() {
        assert_failed(&settle(
            downloading(42, 1_000),
            ended(42, 1_000, Some(3)),
            DEAD,
        ));
    }

    #[test]
    fn a_crashed_run_whose_pid_an_unrelated_process_took_still_reads_as_failed() {
        assert_failed(&settle(
            downloading(42, 1_000),
            ended(42, 1_000, Some(3)),
            ALIVE,
        ));
    }

    #[test]
    fn a_crash_reads_as_failed_even_after_the_clock_stepped_back() {
        assert_failed(&settle(
            downloading(42, 1_005),
            ended(42, 1_000, Some(3)),
            DEAD,
        ));
    }

    #[test]
    fn a_live_status_started_after_the_run_ended_is_another_update_on_a_reused_pid() {
        let settled = settle(downloading(42, 1_001), ended(42, 1_000, Some(3)), ALIVE);
        assert!(!settled.done, "{settled:?}");
        assert_eq!(settled.phase, "downloading", "{settled:?}");
    }

    #[test]
    fn a_run_that_exited_zero_is_never_reported_as_failed() {
        let settled = settle(downloading(42, 1_000), ended(42, 1_000, Some(0)), DEAD);
        assert!(!settled.done, "{settled:?}");
        assert_eq!(settled.ok, None, "{settled:?}");
    }

    #[test]
    fn a_run_still_going_another_pid_or_a_finished_status_is_left_alone() {
        let running = Some(UpdateRun {
            pid: 42,
            ended: None,
        });
        assert!(!settle(downloading(42, 1_000), running, ALIVE).done);
        assert!(!settle(downloading(42, 1_000), ended(43, 1_000, Some(3)), DEAD).done);
        assert!(!settle(downloading(42, 1_000), None, DEAD).done);
        let mut finished = downloading(42, 1_000);
        finished.done = true;
        finished.ok = Some(true);
        finished.phase = "done".to_string();
        let settled = settle(finished, ended(42, 1_000, Some(3)), DEAD);
        assert_eq!(
            (settled.ok, settled.phase.as_str()),
            (Some(true), "done"),
            "{settled:?}"
        );
    }
}
