use crate::contexts::corpus;
use crate::shared::domain::config::Config;
use crate::shared::domain::dashboard_error::DashboardError;
use crate::shared::infrastructure::index_lock::IndexLock;
use crate::shared::infrastructure::index_paths::IndexPaths;
use crate::shared::infrastructure::processes::{
    belongs_to_another_program, pid_is_alive, pid_runs,
};
use crate::shared::infrastructure::{files, log_file, own_binary};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

static REAPING: Mutex<BTreeSet<u32>> = Mutex::new(BTreeSet::new());

fn reaping() -> MutexGuard<'static, BTreeSet<u32>> {
    REAPING.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct IndexStarted {
    pub started: bool,
    pub pid: u32,
    pub reindex: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct IndexRun {
    pub pid: u32,
    pub reindex: bool,
    pub finished: bool,
    pub ok: Option<bool>,
    pub code: Option<i32>,
    pub log: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct IndexRunView {
    pub run: Option<IndexRun>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Record {
    pid: u32,
    reindex: bool,
    #[serde(default)]
    started_at: u64,
    finished: bool,
    ok: Option<bool>,
    code: Option<i32>,
    log: String,
}

fn record_path(db: &Path) -> PathBuf {
    IndexPaths::of(db).index_run()
}

fn read_record(db: &Path) -> Option<Record> {
    let text = std::fs::read_to_string(record_path(db)).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_record(db: &Path, record: &Record) -> anyhow::Result<()> {
    let bytes = serde_json::to_vec(record)?;
    files::replace_file(&record_path(db), &bytes, None)
}

pub fn run_status(db: &Path) -> IndexRunView {
    let reaping = reaping();
    let run = read_record(db).map(|mut r| {
        if !r.finished && !reaping.contains(&r.pid) && !pid_runs(r.pid, "index") {
            r.finished = true;
            r.ok = None;
            r.code = None;
        }
        IndexRun {
            pid: r.pid,
            reindex: r.reindex,
            finished: r.finished,
            ok: r.ok,
            code: r.code,
            log: r.log,
        }
    });
    IndexRunView { run }
}

fn an_index_is_running(db: &Path) -> bool {
    IndexLock::is_held(db) || progress().is_ok_and(|p| p.is_running())
}

fn write_outcome(db: &Path, pid: u32, ok: bool, code: Option<i32>) {
    if let Some(mut record) = read_record(db).filter(|r| r.pid == pid && !r.finished) {
        record.finished = true;
        record.ok = Some(ok);
        record.code = code;
        let _ = write_record(db, &record);
    }
}

fn record_exit(db: &Path, pid: u32, status: std::io::Result<std::process::ExitStatus>) {
    let mut reaping = reaping();
    write_outcome(
        db,
        pid,
        status.as_ref().is_ok_and(|s| s.success()),
        status.ok().and_then(|s| s.code()),
    );
    reaping.remove(&pid);
}

pub fn hand_over(db: &Path, from: u32, to: u32) {
    let _reaping = reaping();
    if let Some(mut record) = read_record(db).filter(|r| r.pid == from && !r.finished) {
        record.pid = to;
        record.started_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = write_record(db, &record);
    }
}

pub fn record_own_outcome(db: &Path, code: i32) {
    let _reaping = reaping();
    write_outcome(db, std::process::id(), code == 0, Some(code));
}

fn refuse_a_lock_that_nobody_holds(db: &Path) -> Result<(), DashboardError> {
    match IndexLock::holder(db).filter(|pid| belongs_to_another_program(*pid)) {
        Some(pid) => Err(DashboardError::Internal(format!(
            "The file {} says that process {pid} writes the index, but that process is another program. If no rhebok command runs in a terminal, delete that file, then try again.",
            IndexLock::file(db).display()
        ))),
        None => Ok(()),
    }
}

pub fn start(db: &Path, cli: &Path, reindex: bool) -> Result<IndexStarted, DashboardError> {
    refuse_a_lock_that_nobody_holds(db)?;
    if an_index_is_running(db) {
        return Err(DashboardError::Conflict(
            "an index is already running".to_string(),
        ));
    }
    own_binary::require_cli(cli)?;
    let log = IndexPaths::of(db).log();
    let sink = || {
        log_file::open_log_for_append(&log)
            .map(std::process::Stdio::from)
            .unwrap_or_else(|_| std::process::Stdio::null())
    };
    let mut command = std::process::Command::new(cli);
    command.arg("index");
    if reindex {
        command.arg("--reindex");
    }
    let mut child = command
        .stdout(sink())
        .stderr(sink())
        .spawn()
        .map_err(|e| DashboardError::Internal(e.to_string()))?;
    let pid = child.id();
    let started_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let record = Record {
        pid,
        reindex,
        started_at,
        finished: false,
        ok: None,
        code: None,
        log: log.display().to_string(),
    };
    let mut reaping = reaping();
    if let Err(e) = write_record(db, &record) {
        drop(reaping);
        let _ = child.kill();
        let _ = child.wait();
        return Err(DashboardError::Internal(format!("{e:#}")));
    }
    reaping.insert(pid);
    drop(reaping);
    let db = db.to_path_buf();
    std::thread::spawn(move || {
        let status = child.wait();
        record_exit(&db, pid, status);
    });
    Ok(IndexStarted {
        started: true,
        pid,
        reindex,
    })
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RunningProgress {
    #[serde(default)]
    pub phase: corpus::IndexPhase,
    pub pct: f64,
    pub docs_done: u64,
    pub docs_total: u64,
    pub chunks: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub elapsed_s: u64,
    pub eta_s: u64,
    pub pid: u32,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(untagged)]
pub enum Progress {
    Running(RunningProgress),
    Idle { idle: bool },
}

impl Progress {
    pub fn is_running(&self) -> bool {
        matches!(self, Progress::Running(_))
    }
}

pub fn progress() -> Result<Progress, DashboardError> {
    Ok(progress_at(&IndexPaths::of(Config::db_path()).progress()))
}

pub(crate) fn progress_at(path: &std::path::Path) -> Progress {
    let idle = Progress::Idle { idle: true };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return idle;
    };
    let Ok(running) = serde_json::from_str::<RunningProgress>(&raw) else {
        return idle;
    };
    if pid_is_alive(running.pid) && !belongs_to_another_program(running.pid) {
        Progress::Running(running)
    } else {
        idle
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unfinished(pid: u32) -> Record {
        Record {
            pid,
            reindex: false,
            started_at: 1,
            finished: false,
            ok: None,
            code: None,
            log: "x.log".to_string(),
        }
    }

    fn dead_pid() -> u32 {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        pid
    }

    #[test]
    fn a_run_reaped_but_not_yet_recorded_never_reads_as_failed() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let pid = dead_pid();
        write_record(&db, &unfinished(pid)).unwrap();
        reaping().insert(pid);

        let run = run_status(&db).run.unwrap();
        assert!(!run.finished, "{run:?}");
        assert_eq!(run.ok, None);

        record_exit(&db, pid, Ok(std::process::ExitStatus::default()));
        assert!(!reaping().contains(&pid));
        let run = run_status(&db).run.unwrap();
        assert!(run.finished, "{run:?}");
        assert_eq!(run.ok, Some(true));
        assert_eq!(run.code, Some(0));
    }

    #[cfg(unix)]
    #[test]
    fn a_number_that_another_program_took_over_is_no_run_and_its_lock_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let mut other = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let pid = other.id();
        while !belongs_to_another_program(pid) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let paths = IndexPaths::of(&db);
        let running = |pid: u32| {
            format!(
                r#"{{"pct":1.0,"docs_done":1,"docs_total":2,"chunks":1,"bytes_done":1,"bytes_total":2,"elapsed_s":1,"eta_s":1,"pid":{pid}}}"#
            )
        };
        std::fs::write(db.with_extension("lock"), pid.to_string()).unwrap();
        std::fs::write(paths.progress(), running(pid)).unwrap();
        write_record(&db, &unfinished(pid)).unwrap();

        let refused = start(&db, Path::new("/no/rhebok"), false).unwrap_err();
        let isnt_running = !progress_at(&paths.progress()).is_running();
        let finished = run_status(&db).run.unwrap().finished;
        std::fs::write(paths.progress(), running(std::process::id())).unwrap();
        let own_is_running = progress_at(&paths.progress()).is_running();
        std::fs::write(paths.progress(), running(1)).unwrap();
        let system_is_running = progress_at(&paths.progress()).is_running();
        other.kill().unwrap();
        other.wait().unwrap();

        assert!(isnt_running && finished && own_is_running && !system_is_running);
        let words = refused.to_string();
        assert!(matches!(refused, DashboardError::Internal(_)), "{words}");
        assert!(
            words.contains("db.lock") && words.contains(&format!("process {pid} ")),
            "{words}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_reaper_leaves_a_run_that_recorded_its_own_outcome_alone() {
        use std::os::unix::process::ExitStatusExt;
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let pid = dead_pid();
        let mut own = unfinished(pid);
        own.finished = true;
        own.ok = Some(true);
        own.code = Some(0);
        write_record(&db, &own).unwrap();

        record_exit(&db, pid, Ok(std::process::ExitStatus::from_raw(1 << 8)));
        let run = run_status(&db).run.unwrap();
        assert_eq!(
            (run.finished, run.ok, run.code),
            (true, Some(true), Some(0))
        );
    }

    #[test]
    fn a_restarted_index_takes_over_only_the_unfinished_record_of_the_one_it_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let (old, new) = (dead_pid(), dead_pid());
        write_record(&db, &unfinished(old)).unwrap();
        hand_over(&db, old, new);
        assert_eq!(read_record(&db).unwrap().pid, new);

        let other = dead_pid();
        hand_over(&db, other, old);
        assert_eq!(read_record(&db).unwrap().pid, new);

        let mut done = unfinished(old);
        done.finished = true;
        write_record(&db, &done).unwrap();
        hand_over(&db, old, new);
        assert_eq!(read_record(&db).unwrap().pid, old);
    }

    #[test]
    fn a_process_records_its_own_outcome_only_on_a_record_that_names_it() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        write_record(&db, &unfinished(std::process::id())).unwrap();
        record_own_outcome(&db, 1);
        let run = run_status(&db).run.unwrap();
        assert_eq!(
            (run.finished, run.ok, run.code),
            (true, Some(false), Some(1))
        );

        let other = dead_pid();
        write_record(&db, &unfinished(other)).unwrap();
        record_own_outcome(&db, 0);
        let raw: Record = read_record(&db).unwrap();
        assert!(!raw.finished);
        assert_eq!(raw.pid, other);
    }
}
