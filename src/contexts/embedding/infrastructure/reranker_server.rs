use super::autostart::{self, Decision};
use super::local_model::files::{self, FileSpec};
use crate::shared::domain::config::{Config, RerankConfig};
use crate::shared::infrastructure::index_paths::IndexPaths;
use crate::shared::infrastructure::log_file;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const PROGRAM: &str = "llama-server";
pub const DEFAULT_URL: &str = "http://127.0.0.1:18088";
pub const LABEL: &str = "bge-reranker-v2-m3";
pub const SETUP: &str = "rhebok reranker setup";
pub const SLOWEST_START: Duration = Duration::from_secs(60);
const REPO: &str = "gpustack/bge-reranker-v2-m3-GGUF";
const REVISION: &str = "3093af03b1a635e67b084b1d8c03c5f5e020fd05";
const LONGEST_INPUT: &str = "8192";
const UNLOAD_AFTER_SECS: &str = "1800";
const ONLY_WARNINGS: &str = "2";
const PROBE_LIMIT: Duration = Duration::from_millis(500);

pub const MODEL: FileSpec = FileSpec {
    remote: "bge-reranker-v2-m3-Q8_0.gguf",
    local: "bge-reranker-v2-m3-Q8_0.gguf",
    sha256: "a43c7c9b11a4c1517e5bf95151960e1621d1b72f7a493364b01e386cf1aaa1d3",
    bytes: 635676416,
};

pub fn model_dir() -> PathBuf {
    Config::db_path().with_file_name("models").join(LABEL)
}

pub fn model_root(base: &str) -> String {
    files::root_url(base, REPO, REVISION)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub host: String,
    pub port: u16,
}

pub fn local_address(url: &str) -> Option<Address> {
    let parsed = reqwest::Url::parse(url.trim()).ok()?;
    if parsed.scheme() != "http" || !matches!(parsed.path(), "" | "/") {
        return None;
    }
    let host = match parsed.host()? {
        url::Host::Domain("localhost") => "127.0.0.1".to_string(),
        url::Host::Ipv4(ip) if ip.is_loopback() => ip.to_string(),
        url::Host::Ipv6(ip) if ip.is_loopback() => ip.to_string(),
        _ => return None,
    };
    Some(Address {
        host,
        port: parsed.port_or_known_default()?,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    Ready,
    Loading,
    Down,
}

pub fn health(url: &str) -> Health {
    let answer = reqwest::blocking::Client::new()
        .get(format!("{}/health", url.trim().trim_end_matches('/')))
        .timeout(PROBE_LIMIT)
        .send();
    match answer {
        Ok(r) if r.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE => Health::Loading,
        Ok(_) => Health::Ready,
        Err(_) => Health::Down,
    }
}

pub fn wait_until_ready(url: &str, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        if health(url) == Health::Ready {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Started { pid: u32 },
    Starting { age_secs: u64 },
    GaveUp { count: u32, log: PathBuf },
    NoProgram,
    NoModel,
    NotALocalAddress,
    CouldNotStart(String),
}

impl Outcome {
    pub fn advice(&self) -> String {
        match self {
            Outcome::Started { pid } => format!(
                "rhebok is starting the reranker in the background (pid {pid}); it is ready in \
                 a few seconds"
            ),
            Outcome::Starting { age_secs } => {
                format!("the reranker started {age_secs}s ago and is still coming up")
            }
            Outcome::GaveUp { count, log } => format!(
                "rhebok started the reranker {count} times in the last hour and it is still not \
                 answering, so it stopped trying for now; read {}",
                log.display()
            ),
            Outcome::NoProgram => {
                format!("{PROGRAM} is not installed; install llama.cpp, then run `{SETUP}`")
            }
            Outcome::NoModel => {
                format!("the reranker's model file is missing or incomplete; run `{SETUP}`")
            }
            Outcome::NotALocalAddress => {
                "[rerank] url is not an http address on this computer, so rhebok cannot start a \
                 server there"
                    .to_string()
            }
            Outcome::CouldNotStart(why) => format!("rhebok could not start the reranker ({why})"),
        }
    }
}

pub fn find_program() -> Option<PathBuf> {
    autostart::find_program(PROGRAM, &autostart::search_dirs())
}

pub fn start(cfg: &RerankConfig, db: &Path) -> Outcome {
    let Some(address) = local_address(&cfg.url) else {
        return Outcome::NotALocalAddress;
    };
    let Some(program) = find_program() else {
        return Outcome::NoProgram;
    };
    let server = Server {
        program,
        model: model_dir().join(MODEL.local),
        name: cfg.model.clone(),
        address,
    };
    if !is_whole(&server.model) {
        return Outcome::NoModel;
    }
    server.start(db, autostart::unix_now())
}

fn is_whole(model: &Path) -> bool {
    std::fs::metadata(model).is_ok_and(|m| m.is_file() && m.len() == MODEL.bytes)
}

pub struct Server {
    pub program: PathBuf,
    pub model: PathBuf,
    pub name: String,
    pub address: Address,
}

impl Server {
    pub fn start(&self, db: &Path, now: u64) -> Outcome {
        let paths = IndexPaths::of(db);
        let (state, log) = (paths.reranker_starts(), paths.reranker_log());
        let starts = autostart::read_starts(&state);
        match autostart::decide(starts, now) {
            Decision::Starting { age_secs } => return Outcome::Starting { age_secs },
            Decision::GaveUp { count } => return Outcome::GaveUp { count, log },
            Decision::Start => {}
        }
        if let Err(e) = autostart::write_starts(&state, starts.after_a_start(now)) {
            return Outcome::CouldNotStart(format!("could not write {}: {e}", state.display()));
        }
        match self.spawn(&log) {
            Ok(pid) => Outcome::Started { pid },
            Err(e) => Outcome::CouldNotStart(format!("{}: {e}", self.program.display())),
        }
    }

    fn spawn(&self, log: &Path) -> std::io::Result<u32> {
        let sink = || {
            log_file::open_log_for_append(log)
                .map(Stdio::from)
                .unwrap_or_else(|_| Stdio::null())
        };
        let mut command = Command::new(&self.program);
        command
            .arg("--model")
            .arg(&self.model)
            .args(["--alias", &self.name, "--reranking", "--offline", "--no-ui"])
            .args(["--no-slots", "--cors-origins", "localhost"])
            .args(["--host", &self.address.host])
            .args(["--port", &self.address.port.to_string()])
            .args(["--ctx-size", LONGEST_INPUT])
            .args(["--batch-size", LONGEST_INPUT])
            .args(["--ubatch-size", LONGEST_INPUT])
            .args(["--sleep-idle-seconds", UNLOAD_AFTER_SECS])
            .args(["--log-verbosity", ONLY_WARNINGS])
            .stdin(Stdio::null())
            .stdout(sink())
            .stderr(sink());
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        Ok(command.spawn()?.id())
    }
}

pub fn is_ours(argv: &[String], model: &Path) -> bool {
    let runs_the_program = argv
        .first()
        .and_then(|program| Path::new(program).file_name())
        .is_some_and(|name| name == PROGRAM);
    runs_the_program && argv.iter().any(|arg| Path::new(arg) == model)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const NOW: u64 = 1_800_000_000;

    fn recording_server(dir: &Path) -> Server {
        let program = dir.join(PROGRAM);
        let seen = dir.join("seen");
        std::fs::write(
            &program,
            format!("#!/bin/sh\necho \"$@\" >> '{}'\n", seen.display()),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        Server {
            program,
            model: dir.join("model.gguf"),
            name: "a-name".into(),
            address: local_address("http://localhost:18088").unwrap(),
        }
    }

    fn what_it_was_asked(dir: &Path) -> String {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let seen = std::fs::read_to_string(dir.join("seen")).unwrap_or_default();
            if seen.ends_with('\n') || Instant::now() > deadline {
                return seen;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_start_serves_the_model_on_the_configured_address_only_once() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let server = recording_server(dir.path());
        assert!(matches!(server.start(&db, NOW), Outcome::Started { .. }));
        let asked = what_it_was_asked(dir.path());
        let model = format!("--model {}", dir.path().join("model.gguf").display());
        for part in [
            model.as_str(),
            "--alias a-name",
            "--reranking",
            "--offline",
            "--no-slots",
            "--cors-origins localhost",
            "--host 127.0.0.1",
            "--port 18088",
            "--sleep-idle-seconds 1800",
        ] {
            assert!(asked.contains(part), "{part} is missing from {asked}");
        }
        assert_eq!(
            server.start(&db, NOW + 5),
            Outcome::Starting { age_secs: 5 }
        );
    }

    #[test]
    fn a_server_that_keeps_dying_is_given_up_on() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let server = recording_server(dir.path());
        for minute in 0..3 {
            let outcome = server.start(&db, NOW + minute * 60);
            assert!(matches!(outcome, Outcome::Started { .. }), "{outcome:?}");
        }
        let log = IndexPaths::of(&db).reranker_log();
        assert_eq!(
            server.start(&db, NOW + 240),
            Outcome::GaveUp { count: 3, log }
        );
    }

    #[test]
    fn only_a_plain_address_on_this_computer_can_be_served() {
        let at = |url: &str| local_address(url).map(|a| format!("{} {}", a.host, a.port));
        assert_eq!(at(DEFAULT_URL).as_deref(), Some("127.0.0.1 18088"));
        assert_eq!(
            at("http://localhost:9000/").as_deref(),
            Some("127.0.0.1 9000")
        );
        assert_eq!(at("http://[::1]:9000").as_deref(), Some("::1 9000"));
        for elsewhere in [
            "",
            "https://127.0.0.1:9000",
            "http://192.168.1.4:9000",
            "http://example.com",
            "http://127.0.0.1:9000/prefix",
        ] {
            assert_eq!(at(elsewhere), None, "{elsewhere}");
        }
    }

    #[test]
    fn only_a_llama_server_with_rhebok_s_model_is_rhebok_s() {
        let model = Path::new("/data/models/m.gguf");
        let argv = |line: &str| -> Vec<String> { line.split(' ').map(String::from).collect() };
        assert!(is_ours(
            &argv("/opt/bin/llama-server --model /data/models/m.gguf --port 1"),
            model
        ));
        assert!(!is_ours(
            &argv("/opt/bin/llama-server --model /elsewhere/m.gguf"),
            model
        ));
        assert!(!is_ours(&argv("vim /data/models/m.gguf"), model));
    }

    #[test]
    fn nothing_listening_is_down() {
        assert_eq!(health("http://127.0.0.1:1"), Health::Down);
    }
}
