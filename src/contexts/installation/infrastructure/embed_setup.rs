use crate::contexts::corpus;
use crate::contexts::embedding::local_model::protocol;
use crate::contexts::embedding::{self, choice, onnx, LOCAL_REMOTE_CONFLICT, NO_LOCAL_EMBED_BUILD};
use crate::shared::domain::config::{Config, EmbedBackend};
use crate::shared::domain::dashboard_error::DashboardError;
use crate::shared::infrastructure::index_paths::IndexPaths;
use crate::shared::infrastructure::{files, log_file, own_binary};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const EMBED_TEST_TEXT: &str = "rhebok connection test";

#[derive(Debug, Clone, serde::Serialize)]
pub struct EmbedTest {
    pub ok: bool,
    pub latency_ms: u64,
    pub dimensions: Option<usize>,
    pub backend: &'static str,
    pub url: Option<String>,
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn embed_target(cfg: &Config) -> (&'static str, Option<String>, Option<String>) {
    let remote = cfg.embed.remote.is_some() || cfg.embed.remote_error.is_some();
    match &cfg.embed.remote {
        Some(r) => ("remote", Some(r.url.clone()), Some(r.model.clone())),
        None if remote => ("remote", None, None),
        None if cfg.embed.backend == EmbedBackend::Local => {
            ("local", None, Some(cfg.embed.model.clone()))
        }
        None => (
            "ollama",
            Some(cfg.embed.ollama_url.clone()),
            Some(cfg.embed.model.clone()),
        ),
    }
}

pub fn test(config_path: &Path) -> EmbedTest {
    let cfg = Config::load_from(config_path);
    let (backend, url, model) = embed_target(&cfg);
    let started = std::time::Instant::now();
    let result = embedding::for_config(&cfg.embed).and_then(|embedder| {
        let _priority = corpus::QueryPriority::announce(&Config::db_path());
        embedder.embed_query(EMBED_TEST_TEXT)
    });
    let latency_ms = started.elapsed().as_millis() as u64;
    match result {
        Ok(vector) => EmbedTest {
            ok: true,
            latency_ms,
            dimensions: Some(vector.len()),
            backend,
            url,
            model,
            error: None,
        },
        Err(e) => EmbedTest {
            ok: false,
            latency_ms,
            dimensions: None,
            backend,
            url,
            model,
            error: Some(format!("{e:#}")),
        },
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct LocalSetup {
    pub running: bool,
    pub ok: Option<bool>,
    pub code: Option<i32>,
    pub log: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct LocalEmbed {
    pub supported: bool,
    pub reason: Option<&'static str>,
    pub backend: &'static str,
    pub gemma: bool,
    pub runtime: Option<PathBuf>,
    pub files: String,
    pub model_dir: PathBuf,
    pub server: Option<protocol::Stats>,
    pub load_failure: Option<String>,
    pub socket_too_long: bool,
    pub process: String,
    pub runtime_install: &'static str,
    pub setup: LocalSetup,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct LocalSetupStarted {
    pub started: bool,
    pub pid: u32,
}

pub fn local_unsupported(cfg: &Config) -> Option<&'static str> {
    if !cfg!(feature = "local-embed") {
        Some(NO_LOCAL_EMBED_BUILD)
    } else if cfg.embed.remote.is_some() || cfg.embed.remote_error.is_some() {
        Some(LOCAL_REMOTE_CONFLICT)
    } else {
        None
    }
}

pub fn local(config_path: &Path) -> LocalEmbed {
    let cfg = Config::load_from(config_path);
    let reason = local_unsupported(&cfg);
    let snapshot = crate::contexts::embedding::local::LocalSnapshot::read(&cfg);
    let (backend, _, _) = embed_target(&cfg);
    LocalEmbed {
        supported: reason.is_none(),
        reason,
        backend,
        gemma: cfg.embed.model == choice::GEMMA.model,
        process: snapshot.process_line(),
        runtime_install: onnx::RUNTIME_INSTALL,
        runtime: snapshot.runtime,
        files: match snapshot.files {
            Ok(()) => "ok".to_string(),
            Err(problem) => problem,
        },
        model_dir: snapshot.model_dir,
        server: snapshot.server,
        load_failure: snapshot.load_failure,
        socket_too_long: snapshot.socket_too_long,
        setup: local_setup_status(&Config::db_path()),
    }
}

static REAPING: Mutex<BTreeSet<u32>> = Mutex::new(BTreeSet::new());

fn reaping() -> MutexGuard<'static, BTreeSet<u32>> {
    REAPING.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct SetupRecord {
    pid: u32,
    finished: bool,
    ok: Option<bool>,
    code: Option<i32>,
    log: String,
}

fn record_path(db: &Path) -> PathBuf {
    IndexPaths::of(db).embed_setup()
}

fn outcome_path(db: &Path) -> PathBuf {
    IndexPaths::of(db).embed_setup_outcome()
}

fn live_path(outcome: &Path) -> PathBuf {
    let mut path = outcome.as_os_str().to_owned();
    path.push(".live");
    PathBuf::from(path)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SetupOutcome {
    pid: u32,
    ok: bool,
    error: Option<String>,
}

pub struct SetupRun {
    _live: std::fs::File,
    outcome: PathBuf,
}

fn open_live(outcome: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(live_path(outcome))
}

pub fn begin_setup_run(outcome: &Path) -> anyhow::Result<SetupRun> {
    use anyhow::Context;
    use std::os::fd::AsRawFd;
    let live = open_live(outcome)
        .with_context(|| format!("could not open {}", live_path(outcome).display()))?;
    if unsafe { libc::flock(live.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(std::io::Error::last_os_error())
            .with_context(|| format!("could not lock {}", live_path(outcome).display()));
    }
    let _ = std::fs::remove_file(outcome);
    Ok(SetupRun {
        _live: live,
        outcome: outcome.to_path_buf(),
    })
}

impl SetupRun {
    pub fn finish<T>(self, result: &anyhow::Result<T>) {
        let error = result.as_ref().err().map(|e| {
            format!("{e:#}")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        });
        let written = SetupOutcome {
            pid: std::process::id(),
            ok: error.is_none(),
            error,
        };
        if let Ok(bytes) = serde_json::to_vec(&written) {
            let _ = files::replace_file(&self.outcome, &bytes, None);
        }
    }
}

fn setup_run_is_live(outcome: &Path) -> bool {
    use std::os::fd::AsRawFd;
    let Ok(live) = open_live(outcome) else {
        return false;
    };
    if unsafe { libc::flock(live.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        unsafe { libc::flock(live.as_raw_fd(), libc::LOCK_UN) };
        return false;
    }
    std::io::Error::last_os_error().kind() == std::io::ErrorKind::WouldBlock
}

fn read_outcome(db: &Path, pid: u32) -> Option<SetupOutcome> {
    let text = std::fs::read_to_string(outcome_path(db)).ok()?;
    serde_json::from_str::<SetupOutcome>(&text)
        .ok()
        .filter(|o| o.pid == pid)
}

fn read_record(db: &Path) -> Option<SetupRecord> {
    let text = std::fs::read_to_string(record_path(db)).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_record(db: &Path, record: &SetupRecord) -> anyhow::Result<()> {
    let bytes = serde_json::to_vec(record)?;
    files::replace_file(&record_path(db), &bytes, None)
}

fn still_running(db: &Path, record: &SetupRecord, reaping: &BTreeSet<u32>) -> bool {
    !record.finished && (reaping.contains(&record.pid) || setup_run_is_live(&outcome_path(db)))
}

pub fn local_setup_status(db: &Path) -> LocalSetup {
    let reaping = reaping();
    match read_record(db) {
        None => LocalSetup {
            running: false,
            ok: None,
            code: None,
            log: None,
            error: None,
        },
        Some(record) => {
            let running = still_running(db, &record, &reaping);
            let outcome = read_outcome(db, record.pid);
            let ok = match (running, record.finished, &outcome) {
                (true, _, _) => None,
                (false, true, _) => record.ok,
                (false, false, Some(outcome)) => Some(outcome.ok),
                (false, false, None) => Some(false),
            };
            LocalSetup {
                running,
                ok,
                code: record.code,
                error: match ok {
                    Some(false) => outcome.and_then(|o| o.error),
                    _ => None,
                },
                log: Some(record.log),
            }
        }
    }
}

fn record_exit(db: &Path, pid: u32, status: std::io::Result<std::process::ExitStatus>) {
    let mut reaping = reaping();
    if let Some(mut record) = read_record(db).filter(|r| r.pid == pid && !r.finished) {
        record.finished = true;
        record.ok = Some(status.as_ref().is_ok_and(|s| s.success()));
        record.code = status.ok().and_then(|s| s.code());
        let _ = write_record(db, &record);
    }
    reaping.remove(&pid);
}

pub fn start_local_setup(
    db: &Path,
    config_path: &Path,
    cli: &Path,
) -> Result<LocalSetupStarted, DashboardError> {
    let mut reaping = reaping();
    if read_record(db).is_some_and(|r| still_running(db, &r, &reaping)) {
        return Err(DashboardError::Conflict(
            "local embedding is already being set up".to_string(),
        ));
    }
    if let Err(e) = crate::contexts::installation::local::refuse_another_model(config_path) {
        return Err(DashboardError::Conflict(format!("{e:#}")));
    }
    own_binary::require_cli(cli)?;
    let _ = std::fs::remove_file(outcome_path(db));
    let log = IndexPaths::of(db).log();
    let sink = || {
        log_file::open_log_for_append(&log)
            .map(std::process::Stdio::from)
            .unwrap_or_else(|_| std::process::Stdio::null())
    };
    let mut child = std::process::Command::new(cli)
        .arg("embed-setup")
        .arg("--outcome-file")
        .arg(outcome_path(db))
        .stdin(std::process::Stdio::null())
        .stdout(sink())
        .stderr(sink())
        .spawn()
        .map_err(|e| DashboardError::Internal(e.to_string()))?;
    let pid = child.id();
    let record = SetupRecord {
        pid,
        finished: false,
        ok: None,
        code: None,
        log: log.display().to_string(),
    };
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
    Ok(LocalSetupStarted { started: true, pid })
}

#[cfg(test)]
mod tests {
    fn record_left_by_an_earlier_dashboard(db: &Path) {
        write_record(
            db,
            &SetupRecord {
                pid: std::process::id(),
                finished: false,
                ok: None,
                code: None,
                log: db.with_extension("log").display().to_string(),
            },
        )
        .unwrap();
    }

    fn once_settled(db: &Path) -> LocalSetup {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let status = local_setup_status(db);
            if !status.running || std::time::Instant::now() > deadline {
                return status;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn a_setup_left_by_an_earlier_dashboard_reads_from_its_own_outcome_not_its_pid() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        record_left_by_an_earlier_dashboard(&db);

        let run = begin_setup_run(&outcome_path(&db)).unwrap();
        let during = local_setup_status(&db);
        assert!(during.running);
        assert_eq!(during.ok, None);

        run.finish(&anyhow::Ok(()));
        let after = once_settled(&db);
        assert!(!after.running);
        assert_eq!(after.ok, Some(true));
        assert_eq!(after.error, None);
    }

    #[test]
    fn a_setup_that_died_without_an_outcome_is_not_running_even_while_its_pid_is_alive() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        record_left_by_an_earlier_dashboard(&db);

        let status = local_setup_status(&db);
        assert!(!status.running);
        assert_eq!(status.ok, Some(false));
        assert!(start_local_setup(
            &db,
            &dir.path().join("config.toml"),
            &dir.path().join("missing")
        )
        .is_err_and(
            |e| !matches!(e, DashboardError::Conflict(ref m) if m.contains("already being set up"))
        ));
    }

    #[test]
    fn a_failed_setup_reports_its_own_error() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        record_left_by_an_earlier_dashboard(&db);

        begin_setup_run(&outcome_path(&db))
            .unwrap()
            .finish::<()>(&Err(anyhow::anyhow!("ONNX Runtime\nis missing")));
        let status = once_settled(&db);
        assert_eq!(status.ok, Some(false));
        assert_eq!(status.error.as_deref(), Some("ONNX Runtime is missing"));
    }

    use super::*;

    #[test]
    fn a_local_backend_is_named_as_local_with_no_ollama_url() {
        let mut cfg = Config::default();
        assert_eq!(embed_target(&cfg).0, "ollama");
        assert_eq!(
            embed_target(&cfg).1.as_deref(),
            Some(cfg.embed.ollama_url.as_str())
        );
        cfg.embed.backend = EmbedBackend::Local;
        cfg.embed.model = crate::contexts::embedding::choice::GEMMA.model.to_string();
        assert_eq!(
            embed_target(&cfg),
            (
                "local",
                None,
                Some(crate::contexts::embedding::choice::GEMMA.model.to_string())
            )
        );
        cfg.embed.remote_error = Some("broken env file".into());
        assert_eq!(embed_target(&cfg), ("remote", None, None));
    }

    #[test]
    fn local_embedding_is_unsupported_without_the_build_or_beside_a_remote() {
        let mut cfg = Config::default();
        if !cfg!(feature = "local-embed") {
            assert_eq!(
                local_unsupported(&cfg),
                Some(crate::contexts::embedding::NO_LOCAL_EMBED_BUILD)
            );
            return;
        }
        assert_eq!(local_unsupported(&cfg), None);
        cfg.embed.remote_error = Some("broken env file".into());
        assert_eq!(
            local_unsupported(&cfg),
            Some(crate::contexts::embedding::LOCAL_REMOTE_CONFLICT)
        );
    }
}
