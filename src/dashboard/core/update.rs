use super::DashboardError;
use crate::setup::install::{fix_for, Fix, InstallCheck};
use crate::shared::infrastructure::index_paths::IndexPaths;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

#[derive(Debug, Clone, serde::Serialize)]
pub struct UpdateStarted {
    pub started: bool,
    pub pid: u32,
}

static UPDATE_RUNS: Mutex<BTreeMap<PathBuf, UpdateRun>> = Mutex::new(BTreeMap::new());
static NEXT_RUN: AtomicU64 = AtomicU64::new(0);

type UpdateRuns = BTreeMap<PathBuf, UpdateRun>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct UpdateRun {
    id: u64,
    pid: u32,
    started_at: u64,
    ended: Option<Ended>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ended {
    at: u64,
    code: Option<i32>,
}

fn update_runs() -> MutexGuard<'static, UpdateRuns> {
    UPDATE_RUNS.lock().unwrap_or_else(|e| e.into_inner())
}

fn spawn_and_reap(
    runs: &mut UpdateRuns,
    status: &Path,
    mut command: std::process::Command,
) -> std::io::Result<u32> {
    let mut child = command.spawn()?;
    let pid = child.id();
    let id = NEXT_RUN.fetch_add(1, Ordering::Relaxed);
    let status = status.to_path_buf();
    runs.insert(
        status.clone(),
        UpdateRun {
            id,
            pid,
            started_at: crate::update::now(),
            ended: None,
        },
    );
    std::thread::spawn(move || {
        let code = child.wait().ok().and_then(|s| s.code());
        if let Some(run) = update_runs().get_mut(&status).filter(|r| r.id == id) {
            run.ended = Some(Ended {
                at: crate::update::now(),
                code,
            });
        }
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

fn unreported(run: UpdateRun, ended: Option<Ended>) -> crate::update::Status {
    let (phase, message, done, ok) = match ended {
        None => ("starting", String::new(), false, None),
        Some(ended) => (
            "failed",
            format!(
                "the update process ended with {} before it reported any progress",
                exit_code_text(ended.code)
            ),
            true,
            Some(false),
        ),
    };
    crate::update::Status {
        pid: run.pid,
        started_at: run.started_at,
        from: env!("CARGO_PKG_VERSION").to_string(),
        to: None,
        phase: phase.to_string(),
        message,
        done,
        ok,
    }
}

fn resolve(
    file: Option<crate::update::Status>,
    run: Option<UpdateRun>,
) -> Option<crate::update::Status> {
    let Some(run) = run else {
        return file;
    };
    let alive = file
        .as_ref()
        .is_some_and(|s| crate::index::pid_is_alive(s.pid));
    match file {
        Some(s) if s.pid == run.pid => return Some(settle(s, Some(run), alive)),
        Some(s) if alive && !s.done => return Some(s),
        _ => {}
    }
    match run.ended {
        None => Some(unreported(run, None)),
        Some(ended)
            if ended.code != Some(0) && file.as_ref().is_none_or(|s| s.started_at <= ended.at) =>
        {
            Some(unreported(run, Some(ended)))
        }
        Some(_) => file,
    }
}

fn status_with(
    paths: &crate::shared::infrastructure::install_paths::Paths,
    run: Option<UpdateRun>,
) -> Option<crate::update::Status> {
    resolve(crate::update::Status::read(&paths.update_status), run)
}

pub fn start(
    paths: &crate::shared::infrastructure::install_paths::Paths,
    cli: &Path,
) -> Result<UpdateStarted, DashboardError> {
    let mut runs = update_runs();
    if let Some(why) = refusal(paths, runs.get(&paths.update_status).copied()) {
        return Err(DashboardError::Conflict(why));
    }
    require_cli(cli)?;
    let log = IndexPaths::of(&paths.db).log();
    let sink = || {
        crate::shared::infrastructure::log_file::open_log_for_append(&log)
            .map(std::process::Stdio::from)
            .unwrap_or_else(|_| std::process::Stdio::null())
    };
    let mut command = std::process::Command::new(cli);
    command
        .args(["update", "--yes", "--quiet"])
        .stdout(sink())
        .stderr(sink());
    let pid = spawn_and_reap(&mut runs, &paths.update_status, command)
        .map_err(|e| DashboardError::Internal(e.to_string()))?;
    Ok(UpdateStarted { started: true, pid })
}

pub fn status_now(
    paths: &crate::shared::infrastructure::install_paths::Paths,
) -> Option<crate::update::Status> {
    let run_before_the_read = update_runs().get(&paths.update_status).copied();
    status_with(paths, run_before_the_read)
}

fn running_now(
    paths: &crate::shared::infrastructure::install_paths::Paths,
    run: Option<UpdateRun>,
) -> Option<String> {
    if let Some(s) =
        status_with(paths, run).filter(|s| !s.done && crate::index::pid_is_alive(s.pid))
    {
        return Some(s.phase);
    }
    run.filter(|r| r.ended.is_none())
        .map(|r| format!("pid {} has not exited", r.pid))
}

fn refusal(
    paths: &crate::shared::infrastructure::install_paths::Paths,
    run: Option<UpdateRun>,
) -> Option<String> {
    if crate::index::IndexLock::is_held(&paths.db) {
        return Some("an index is running; wait for it to finish".to_string());
    }
    running_now(paths, run).map(|what| format!("an update is already running ({what})"))
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct RestartStarted {
    pub started: bool,
    pub pid: u32,
    pub dashboard_pid: u32,
}

pub fn restart(
    paths: &crate::shared::infrastructure::install_paths::Paths,
) -> Result<RestartStarted, DashboardError> {
    let run = update_runs().get(&paths.update_status).copied();
    if let Some(what) = running_now(paths, run) {
        return Err(DashboardError::Conflict(format!(
            "an update is running ({what}); restart once it finishes"
        )));
    }
    let cli =
        crate::restart::binary(paths).map_err(|e| DashboardError::Internal(format!("{e:#}")))?;
    require_cli(&cli)?;
    let log = IndexPaths::of(&paths.db).log();
    let sink = || {
        crate::shared::infrastructure::log_file::open_log_for_append(&log)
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

pub fn require_cli(cli: &Path) -> Result<(), DashboardError> {
    if is_runnable(cli) {
        return Ok(());
    }
    let missing = InstallCheck {
        name: "binary",
        ok: false,
        detail: format!("{} is not an executable file", cli.display()),
    };
    let fix = match fix_for(&missing, cli, false) {
        Some(Fix::Command { command }) => command,
        Some(Fix::Manual { text }) => text,
        Some(Fix::Connect { agent }) => agent.to_string(),
        None => String::new(),
    };
    Err(DashboardError::CliMissing { fix })
}

#[cfg(unix)]
fn is_runnable(cli: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(cli).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_runnable(cli: &Path) -> bool {
    cli.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_now_leaves_a_live_update_alone_when_its_pid_was_a_crashed_runs() {
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::shared::infrastructure::install_paths::Paths::at(
            dir.path(),
            Vec::new(),
            dir.path().join("claude"),
        );
        let live = std::process::id();
        std::fs::write(
            &paths.update_status,
            serde_json::to_string(&downloading(live, 1_001)).unwrap(),
        )
        .unwrap();
        update_runs().insert(
            paths.update_status.clone(),
            ended(live, 1_000, Some(3)).unwrap(),
        );
        let status = status_now(&paths);
        update_runs().remove(&paths.update_status);
        let status = status.expect("the status file reads back");
        assert!(!status.done, "{status:?}");
        assert_eq!(status.phase, "downloading", "{status:?}");
    }

    #[test]
    fn an_update_child_is_reaped_and_its_exit_code_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let status = dir.path().join("update.status");
        let mut command = std::process::Command::new("sh");
        command.args(["-c", "exit 3"]);
        let pid = spawn_and_reap(&mut update_runs(), &status, command).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let run = update_runs().get(&status).copied();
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
            id: 0,
            pid,
            started_at: 0,
            ended: Some(Ended { at, code }),
        })
    }

    fn spawned(pid: u32, started_at: u64, ended: Option<Ended>) -> Option<UpdateRun> {
        Some(UpdateRun {
            id: 0,
            pid,
            started_at,
            ended,
        })
    }

    #[test]
    fn a_run_with_no_status_of_its_own_reads_as_starting_then_as_failed() {
        let stale = downloading(9_999_999, 900);
        let starting = resolve(Some(stale.clone()), spawned(42, 1_000, None)).unwrap();
        assert_eq!(
            (starting.pid, starting.phase.as_str(), starting.done),
            (42, "starting", false),
            "{starting:?}"
        );
        let early = Some(Ended {
            at: 1_001,
            code: Some(1),
        });
        let failed = resolve(Some(stale), spawned(42, 1_000, early)).unwrap();
        assert_eq!(
            (failed.pid, failed.phase.as_str(), failed.ok),
            (42, "failed", Some(false)),
            "{failed:?}"
        );
        assert_eq!(
            failed.message,
            "the update process ended with exit code 1 before it reported any progress"
        );
        assert!(resolve(None, spawned(42, 1_000, early)).unwrap().done);
    }

    #[test]
    fn a_live_or_later_update_outranks_a_run_that_never_reported() {
        let early = spawned(
            42,
            1_000,
            Some(Ended {
                at: 1_001,
                code: Some(1),
            }),
        );
        let live = downloading(std::process::id(), 900);
        assert_eq!(resolve(Some(live), early).unwrap().pid, std::process::id());
        let mut later = downloading(9_999_999, 1_002);
        later.done = true;
        later.ok = Some(true);
        assert_eq!(resolve(Some(later), early).unwrap().pid, 9_999_999);
        let clean = spawned(
            42,
            1_000,
            Some(Ended {
                at: 1_001,
                code: Some(0),
            }),
        );
        assert!(resolve(None, clean).is_none());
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
        let running = spawned(42, 0, None);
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
