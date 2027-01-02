use crate::contexts::embedding;
use crate::shared::domain::config::{EmbedBackend, EmbedConfig};
use crate::shared::infrastructure::index_paths::IndexPaths;
use crate::shared::infrastructure::log_file;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MAX_STARTS: u32 = 3;
pub const STARTING_FOR: Duration = Duration::from_secs(30);
pub const STARTS_COUNT_FOR: Duration = Duration::from_secs(60 * 60);
const OLLAMA_DEFAULT_PORT: u16 = 11434;
const INSTALL_DIRS: &[&str] = &[
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/usr/bin",
    "/Applications/Ollama.app/Contents/Resources",
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Starts {
    pub count: u32,
    pub last: u64,
}

impl Starts {
    fn age(&self, now: u64) -> u64 {
        now.saturating_sub(self.last)
    }

    fn still_counted(&self, now: u64) -> bool {
        self.count > 0 && self.age(now) < STARTS_COUNT_FOR.as_secs()
    }

    pub fn after_a_start(&self, now: u64) -> Starts {
        let count = if self.still_counted(now) {
            self.count + 1
        } else {
            1
        };
        Starts { count, last: now }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Start,
    Starting { age_secs: u64 },
    GaveUp { count: u32 },
}

pub fn decide(starts: Starts, now: u64) -> Decision {
    if !starts.still_counted(now) {
        return Decision::Start;
    }
    if starts.age(now) < STARTING_FOR.as_secs() {
        return Decision::Starting {
            age_secs: starts.age(now),
        };
    }
    if starts.count >= MAX_STARTS {
        return Decision::GaveUp {
            count: starts.count,
        };
    }
    Decision::Start
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Started { pid: u32 },
    Starting { age_secs: u64 },
    GaveUp { count: u32, log: PathBuf },
    NotInstalled,
    TurnedOff,
    NotTheDefaultAddress,
    CouldNotStart(String),
}

impl Outcome {
    pub fn advice(&self) -> String {
        match self {
            Outcome::Started { pid } => format!(
                "rhebok is starting Ollama in the background (pid {pid}); try again in a few \
                 seconds"
            ),
            Outcome::Starting { age_secs } => format!(
                "rhebok started Ollama {age_secs}s ago and it is still coming up; try again in a \
                 few seconds"
            ),
            Outcome::GaveUp { count, log } => format!(
                "rhebok started Ollama {count} times in the last hour and it is still not \
                 answering, so it stopped trying for now; read {} and start it with `ollama \
                 serve`",
                log.display()
            ),
            Outcome::NotInstalled => {
                "Ollama is not installed; get it from https://ollama.com/download".to_string()
            }
            Outcome::TurnedOff | Outcome::NotTheDefaultAddress => {
                "start it with `ollama serve`".to_string()
            }
            Outcome::CouldNotStart(why) => {
                format!("rhebok could not start Ollama ({why}); start it with `ollama serve`")
            }
        }
    }
}

pub fn applies_to(cfg: &EmbedConfig) -> bool {
    cfg.backend != EmbedBackend::Local && cfg.remote.is_none() && cfg.remote_error.is_none()
}

pub fn would_help(cfg: &EmbedConfig, e: &anyhow::Error) -> bool {
    applies_to(cfg) && embedding::unreachable(e)
}

pub fn unavailable_note(cfg: &EmbedConfig, outcome: &Outcome) -> String {
    format!(
        "embedding model unavailable — Ollama is not running at {}; {}",
        cfg.ollama_url,
        outcome.advice()
    )
}

pub fn start_ollama(cfg: &EmbedConfig, db: &Path) -> Outcome {
    if !cfg.start_ollama {
        return Outcome::TurnedOff;
    }
    let Some(host) = listen_address(&cfg.ollama_url) else {
        return Outcome::NotTheDefaultAddress;
    };
    let Some(binary) = find_ollama(&search_dirs()) else {
        return Outcome::NotInstalled;
    };
    start_with(&binary, &host, db, unix_now())
}

pub fn start_with(binary: &Path, host: &str, db: &Path, now: u64) -> Outcome {
    let state = IndexPaths::of(db).ollama_starts();
    let log = log_path(db);
    let starts = read_starts(&state);
    match decide(starts, now) {
        Decision::Starting { age_secs } => return Outcome::Starting { age_secs },
        Decision::GaveUp { count } => return Outcome::GaveUp { count, log },
        Decision::Start => {}
    }
    if let Err(e) = write_starts(&state, starts.after_a_start(now)) {
        return Outcome::CouldNotStart(format!("could not write {}: {e}", state.display()));
    }
    match spawn_serve(binary, host, &log) {
        Ok(pid) => Outcome::Started { pid },
        Err(e) => Outcome::CouldNotStart(format!("{}: {e}", binary.display())),
    }
}

pub fn log_path(db: &Path) -> PathBuf {
    IndexPaths::of(db).ollama_log()
}

pub fn listen_address(url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(url).ok()?;
    if parsed.port_or_known_default() != Some(OLLAMA_DEFAULT_PORT) {
        return None;
    }
    match parsed.host()? {
        url::Host::Domain("localhost") => Some(format!("127.0.0.1:{OLLAMA_DEFAULT_PORT}")),
        url::Host::Ipv4(ip) if ip.is_loopback() => Some(format!("{ip}:{OLLAMA_DEFAULT_PORT}")),
        url::Host::Ipv6(ip) if ip.is_loopback() => Some(format!("[{ip}]:{OLLAMA_DEFAULT_PORT}")),
        _ => None,
    }
}

pub fn find_ollama(dirs: &[PathBuf]) -> Option<PathBuf> {
    find_program("ollama", dirs)
}

pub(super) fn find_program(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter()
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
}

pub(super) fn search_dirs() -> Vec<PathBuf> {
    let on_path = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .unwrap_or_default();
    on_path
        .into_iter()
        .chain(INSTALL_DIRS.iter().map(PathBuf::from))
        .collect()
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub(super) fn read_starts(state: &Path) -> Starts {
    std::fs::read(state)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub(super) fn write_starts(state: &Path, starts: Starts) -> std::io::Result<()> {
    let mut staged = state.as_os_str().to_owned();
    staged.push(".tmp");
    std::fs::write(&staged, serde_json::to_vec(&starts)?)?;
    std::fs::rename(&staged, state)
}

fn spawn_serve(binary: &Path, host: &str, log: &Path) -> std::io::Result<u32> {
    let sink = || {
        log_file::open_log_for_append(log)
            .map(std::process::Stdio::from)
            .unwrap_or_else(|_| std::process::Stdio::null())
    };
    let mut command = std::process::Command::new(binary);
    command
        .arg("serve")
        .env("OLLAMA_HOST", host)
        .stdin(std::process::Stdio::null())
        .stdout(sink())
        .stderr(sink());
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let child = command.spawn()?;
    Ok(child.id())
}

pub(super) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    #[test]
    fn a_first_failure_starts_ollama() {
        assert_eq!(decide(Starts::default(), NOW), Decision::Start);
    }

    #[test]
    fn a_start_that_is_still_coming_up_is_not_repeated() {
        let starts = Starts::default().after_a_start(NOW);
        assert_eq!(
            decide(starts, NOW + 10),
            Decision::Starting { age_secs: 10 }
        );
        assert_eq!(decide(starts, NOW + 30), Decision::Start);
    }

    #[test]
    fn three_starts_in_an_hour_that_did_not_hold_stop_the_retries() {
        let mut starts = Starts::default();
        for minute in [0, 1, 2] {
            let now = NOW + minute * 60;
            assert_eq!(decide(starts, now), Decision::Start, "minute {minute}");
            starts = starts.after_a_start(now);
        }
        assert_eq!(starts.count, 3);
        assert_eq!(decide(starts, NOW + 10 * 60), Decision::GaveUp { count: 3 });
        assert_eq!(
            decide(starts, NOW + 2 * 60 + STARTS_COUNT_FOR.as_secs() - 1),
            Decision::GaveUp { count: 3 }
        );
    }

    #[test]
    fn retries_resume_an_hour_after_the_last_start_and_count_from_one() {
        let starts = Starts {
            count: MAX_STARTS,
            last: NOW,
        };
        let later = NOW + STARTS_COUNT_FOR.as_secs();
        assert_eq!(decide(starts, later), Decision::Start);
        assert_eq!(starts.after_a_start(later).count, 1);
    }

    #[test]
    fn only_ollamas_own_local_address_is_started() {
        assert_eq!(
            listen_address("http://localhost:11434").as_deref(),
            Some("127.0.0.1:11434")
        );
        assert_eq!(
            listen_address("http://127.0.0.1:11434/").as_deref(),
            Some("127.0.0.1:11434")
        );
        assert_eq!(
            listen_address("http://[::1]:11434").as_deref(),
            Some("[::1]:11434")
        );
        for elsewhere in [
            "http://127.0.0.1:1",
            "http://localhost:11435",
            "http://otherhost:11434",
            "http://192.168.1.4:11434",
            "http://localhost",
            "not a url",
        ] {
            assert_eq!(listen_address(elsewhere), None, "{elsewhere}");
        }
    }

    #[test]
    fn only_the_ollama_backend_starts_ollama() {
        let mut cfg: EmbedConfig = toml::from_str("").unwrap();
        assert!(applies_to(&cfg));
        cfg.backend = EmbedBackend::Local;
        assert!(!applies_to(&cfg));
        cfg.backend = EmbedBackend::default();
        cfg.remote_error = Some("bad env file".into());
        assert!(!applies_to(&cfg));
    }

    #[test]
    fn the_setting_turns_starting_off() {
        let dir = tempfile::tempdir().unwrap();
        let cfg: EmbedConfig = toml::from_str("start_ollama = false").unwrap();
        assert_eq!(
            start_ollama(&cfg, &dir.path().join("db")),
            Outcome::TurnedOff
        );
        assert!(!dir.path().join("db.ostart").exists());
    }

    #[test]
    fn the_binary_is_found_only_when_it_is_executable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("plain");
        let runnable = dir.path().join("runnable");
        for d in [&plain, &runnable] {
            std::fs::create_dir(d).unwrap();
            std::fs::write(d.join("ollama"), "#!/bin/sh\n").unwrap();
        }
        std::fs::set_permissions(
            runnable.join("ollama"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        assert_eq!(find_ollama(std::slice::from_ref(&plain)), None);
        assert_eq!(
            find_ollama(&[plain, runnable.clone()]),
            Some(runnable.join("ollama"))
        );
    }

    fn fake_ollama(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let bin = dir.join("ollama");
        let seen = dir.join("seen");
        std::fs::write(
            &bin,
            format!(
                "#!/bin/sh\necho \"$1 $OLLAMA_HOST\" >> '{}'\n",
                seen.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        bin
    }

    fn calls(dir: &Path, expected: usize) -> Vec<String> {
        let seen = dir.join("seen");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let lines: Vec<String> = std::fs::read_to_string(&seen)
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect();
            if lines.len() >= expected || std::time::Instant::now() > deadline {
                return lines;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_start_runs_ollama_serve_on_the_configured_address_and_records_it() {
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_ollama(dir.path());
        let db = dir.path().join("db");

        let outcome = start_with(&bin, "127.0.0.1:11434", &db, NOW);
        assert!(matches!(outcome, Outcome::Started { .. }), "{outcome:?}");
        assert_eq!(
            calls(dir.path(), 1),
            vec!["serve 127.0.0.1:11434".to_string()]
        );
        assert_eq!(read_starts(&db.with_extension("ostart")).count, 1);
        assert_eq!(
            start_with(&bin, "127.0.0.1:11434", &db, NOW + 5),
            Outcome::Starting { age_secs: 5 }
        );
    }

    #[test]
    fn after_three_starts_it_reports_giving_up_and_runs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_ollama(dir.path());
        let db = dir.path().join("db");
        for minute in 0..3 {
            let outcome = start_with(&bin, "127.0.0.1:11434", &db, NOW + minute * 60);
            assert!(matches!(outcome, Outcome::Started { .. }), "{outcome:?}");
        }
        assert_eq!(calls(dir.path(), 3).len(), 3);
        std::fs::remove_file(dir.path().join("seen")).unwrap();

        let outcome = start_with(&bin, "127.0.0.1:11434", &db, NOW + 4 * 60);
        assert_eq!(
            outcome,
            Outcome::GaveUp {
                count: 3,
                log: log_path(&db)
            }
        );
        std::thread::sleep(Duration::from_millis(200));
        assert!(!dir.path().join("seen").exists());
        let advice = outcome.advice();
        assert!(advice.contains("stopped trying"), "{advice}");
        assert!(advice.contains("ollama serve"), "{advice}");
    }

    #[test]
    fn the_note_says_the_embedding_model_is_unavailable() {
        let cfg: EmbedConfig = toml::from_str("").unwrap();
        let note = unavailable_note(&cfg, &Outcome::Started { pid: 42 });
        assert!(
            note.starts_with(
                "embedding model unavailable — Ollama is not running at http://localhost:11434"
            ),
            "{note}"
        );
        assert!(note.contains("pid 42"), "{note}");
    }
}
