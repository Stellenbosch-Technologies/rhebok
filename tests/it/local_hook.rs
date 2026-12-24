use crate::common;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Once;
use std::time::{Duration, Instant};

const GEMMA: &str = "embeddinggemma-2:270m-bf16-text";
const PROMPT: &str = r#"{"prompt":"why did the connection pooler drop sessions"}"#;

struct Scratch {
    dir: tempfile::TempDir,
    ollama: String,
}

impl Scratch {
    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn db(&self) -> PathBuf {
        self.path().join("db")
    }

    fn marker(&self) -> PathBuf {
        self.path().join("db.eload")
    }

    fn socket(&self) -> PathBuf {
        self.path().join("db.embed.sock")
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.path().join("db.log")).unwrap_or_default()
    }

    fn model_dir(&self) -> PathBuf {
        self.path().join("models").join("embeddinggemma-2")
    }

    fn write_config(&self, backend: &str) {
        std::fs::write(
            self.path().join("config.toml"),
            format!(
                "index_transcripts = false\nsources = [\"{}\"]\n\n[embed]\nollama_url = \"{}\"\nmodel = \"{GEMMA}\"\ndimensions = 512\nkeep_alive = \"30m\"\nbackend = \"{backend}\"\n",
                self.path().join("notes").display(),
                self.ollama
            ),
        )
        .unwrap();
    }

    fn place_model_files(&self) {
        std::fs::create_dir_all(self.model_dir()).unwrap();
        for file in rhebok::contexts::embedding::local_model::files::FILES {
            std::fs::write(self.model_dir().join(file.local), b"").unwrap();
        }
    }

    fn rhebok(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rhebok"));
        command
            .env("RHEBOK_DB", self.db())
            .env("RHEBOK_CONFIG", self.path().join("config.toml"))
            .env("HOME", self.path())
            .env("CODEX_HOME", self.path().join("codex"))
            .env_remove("RHEBOK_EMBED_URL")
            .env_remove("RHEBOK_EMBED_MODEL")
            .env_remove("RHEBOK_EMBED_TOKEN")
            .env_remove("ORT_DYLIB_PATH");
        command
    }

    fn run(&self, args: &[&str], stdin: &str) -> Output {
        let mut child = self
            .rhebok()
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }
}

fn pay_the_first_exec_cost_outside_the_deadline() {
    static WARM: Once = Once::new();
    WARM.call_once(|| {
        let _ = Command::new(env!("CARGO_BIN_EXE_rhebok"))
            .arg("--version")
            .stdout(Stdio::null())
            .status();
    });
}

fn indexed(backend: &str) -> Scratch {
    let dir = tempfile::Builder::new()
        .prefix("r")
        .tempdir_in("/tmp")
        .unwrap();
    let scratch = Scratch {
        dir,
        ollama: common::fake_ollama(),
    };
    let notes = scratch.path().join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(
        notes.join("n.md"),
        "# Pooling\n\nPgBouncer runs in transaction mode and drops session state.",
    )
    .unwrap();
    scratch.write_config("ollama");
    let out = scratch.run(&["index"], "");
    assert!(out.status.success(), "{out:?}");
    scratch.write_config(backend);
    pay_the_first_exec_cost_outside_the_deadline();
    scratch
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn wait_for(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    done()
}

fn assert_the_started_server_fails_on_the_checksum(s: &Scratch) {
    let refused = wait_for(Duration::from_secs(20), || {
        s.log().contains("does not match its pinned checksum")
    });
    assert!(refused, "db.log: {}", s.log());
    assert!(
        wait_for(Duration::from_secs(5), || !s.socket().exists()),
        "db.log: {}",
        s.log()
    );
}

#[test]
fn a_cold_local_prompt_injects_nothing_says_why_and_exits_zero() {
    let s = indexed("local");
    s.place_model_files();
    let begun = Instant::now();
    let out = s.run(&["hook", "prompt"], PROMPT);
    let elapsed = begun.elapsed();
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(elapsed < Duration::from_secs(1), "{elapsed:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    assert!(
        err.contains(rhebok::contexts::embedding::local::LOADING_NOTE),
        "{err}"
    );
    assert!(
        err.contains("local embedding model is loading"),
        "the brief's own words: {err}"
    );
    assert!(s.marker().exists(), "{err}");
    assert_the_started_server_fails_on_the_checksum(&s);
}

#[test]
fn a_prompt_after_the_started_server_failed_to_load_names_the_reason_and_db_log() {
    let s = indexed("local");
    s.place_model_files();
    let first = s.run(&["hook", "prompt"], PROMPT);
    assert!(
        stderr(&first).contains(rhebok::contexts::embedding::local::LOADING_NOTE),
        "{first:?}"
    );
    assert_the_started_server_fails_on_the_checksum(&s);
    assert!(s.path().join("db.efail").exists(), "db.log: {}", s.log());
    let out = s.run(&["hook", "prompt"], PROMPT);
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(out.stdout.is_empty(), "{out:?}");
    assert!(
        err.contains(rhebok::contexts::embedding::local::LOAD_FAILED_PREFIX),
        "{err}"
    );
    assert!(
        err.contains("rhebok: the local embedding model failed to load — "),
        "{err}"
    );
    assert!(err.contains("does not match its pinned checksum"), "{err}");
    assert!(err.trim_end().ends_with("; see db.log"), "{err}");
    assert!(!err.contains("is loading"), "{err}");
}

#[test]
fn a_failure_older_than_the_current_start_still_reads_as_loading() {
    let s = indexed("local");
    s.place_model_files();
    let efail = s.path().join("db.efail");
    std::fs::write(&efail, "an earlier server could not load").unwrap();
    let earlier = std::time::SystemTime::now() - Duration::from_secs(10);
    std::fs::File::options()
        .write(true)
        .open(&efail)
        .unwrap()
        .set_modified(earlier)
        .unwrap();
    std::fs::write(s.marker(), "0").unwrap();
    let out = s.run(&["hook", "prompt"], PROMPT);
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(
        err.contains(rhebok::contexts::embedding::local::LOADING_NOTE),
        "{err}"
    );
}

#[test]
fn search_on_a_keyword_only_index_answers_without_the_model() {
    let dir = tempfile::Builder::new()
        .prefix("r")
        .tempdir_in("/tmp")
        .unwrap();
    let s = Scratch {
        dir,
        ollama: "http://127.0.0.1:1".to_string(),
    };
    let notes = s.path().join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(
        notes.join("n.md"),
        "# Pooling\n\nPgBouncer runs in transaction mode and drops session state.",
    )
    .unwrap();
    s.write_config("ollama");
    let indexed = s.run(&["index", "--no-embed"], "");
    assert!(indexed.status.success(), "{indexed:?}");
    s.write_config("local");
    let out = s.run(&["search", "PgBouncer", "transaction"], "");
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("Pooling"),
        "{out:?}"
    );
    assert!(!err.contains("unavailable —"), "{err}");
    assert!(!s.marker().exists(), "{err}");
}

#[test]
fn a_local_prompt_without_model_files_starts_nothing_and_says_how_to_fix_it() {
    let s = indexed("local");
    let out = s.run(&["hook", "prompt"], PROMPT);
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(out.stdout.is_empty(), "{out:?}");
    assert!(
        err.contains(rhebok::contexts::embedding::local::MODEL_FILES_MISSING_NOTE),
        "{err}"
    );
    assert!(
        err.contains("rhebok install --embed-backend local"),
        "{err}"
    );
    assert!(!s.marker().exists(), "{err}");
    assert!(!s.socket().exists(), "{err}");
}

#[test]
fn a_local_prompt_the_embed_process_never_answers_names_the_process_and_db_log() {
    let s = indexed("local");
    s.place_model_files();
    let listener = UnixListener::bind(s.socket()).unwrap();
    let held = std::thread::spawn(move || {
        let mut streams = Vec::new();
        for stream in listener.incoming().take(1) {
            streams.push(stream);
            std::thread::sleep(Duration::from_secs(6));
        }
    });
    let out = s.run(&["hook", "prompt"], PROMPT);
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(out.stdout.is_empty(), "{out:?}");
    assert!(
        err.contains(
            "rhebok: retrieval unavailable — the local embed process did not answer in time; see db.log ("
        ),
        "{err}"
    );
    assert!(!s.marker().exists(), "{err}");
    held.join().unwrap();
}

#[test]
fn session_start_with_the_local_backend_spawns_the_embed_server() {
    let s = indexed("local");
    s.place_model_files();
    let begun = Instant::now();
    let out = s.run(&["hook", "session-start"], r#"{"source":"startup"}"#);
    let elapsed = begun.elapsed();
    assert!(out.status.success(), "{out:?}");
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
    assert!(s.marker().exists(), "db.log: {}", s.log());
    assert!(
        s.log()
            .contains("rhebok: SessionStart starting the local embed process"),
        "db.log: {}",
        s.log()
    );
    assert_the_started_server_fails_on_the_checksum(&s);
}

#[test]
fn session_start_without_model_files_starts_nothing_and_logs_the_fix() {
    let s = indexed("local");
    let out = s.run(&["hook", "session-start"], r#"{"source":"startup"}"#);
    assert!(out.status.success(), "{out:?}");
    assert!(!s.marker().exists(), "db.log: {}", s.log());
    assert!(
        s.log()
            .contains(rhebok::contexts::embedding::local::MODEL_FILES_MISSING_NOTE),
        "db.log: {}",
        s.log()
    );
}

#[test]
fn session_start_against_a_live_embed_process_starts_nothing() {
    let s = indexed("local");
    s.place_model_files();
    let _listener = UnixListener::bind(s.socket()).unwrap();
    let out = s.run(&["hook", "session-start"], r#"{"source":"startup"}"#);
    assert!(out.status.success(), "{out:?}");
    assert!(!s.marker().exists(), "db.log: {}", s.log());
    assert!(
        s.log()
            .contains("rhebok: SessionStart found the local embed process already running"),
        "db.log: {}",
        s.log()
    );
}

#[test]
fn an_ollama_config_never_touches_the_embed_socket() {
    let s = indexed("ollama");
    s.place_model_files();
    let out = s.run(&["hook", "prompt"], PROMPT);
    assert!(out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("rhebok-context"),
        "{out:?}"
    );
    let session = s.run(&["hook", "session-start"], r#"{"source":"startup"}"#);
    assert!(session.status.success(), "{session:?}");
    assert!(!s.marker().exists(), "db.log: {}", s.log());
    assert!(!s.socket().exists(), "db.log: {}", s.log());
    assert!(!s.log().contains("embed process"), "db.log: {}", s.log());
}

struct FakeGemma;

impl rhebok::contexts::embedding::local_model::model::LocalModel for FakeGemma {
    fn embed_one(&mut self, _prefixed: &str) -> anyhow::Result<Vec<f32>> {
        Ok(vec![0.044; rhebok::contexts::embedding::local_model::model::NATIVE_DIMS])
    }
}

fn ask_to_exit(socket: &Path) {
    if let Ok(mut stream) = UnixStream::connect(socket) {
        let _ = stream.write_all(b"{\"v\":1,\"kind\":\"exit\"}\n");
        let mut reply = String::new();
        let _ = BufReader::new(stream).read_line(&mut reply);
    }
}

#[test]
fn search_waits_for_an_embed_process_that_is_still_loading() {
    let s = indexed("local");
    s.place_model_files();
    std::fs::write(s.marker(), "0").unwrap();
    let socket = s.socket();
    let server = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        let listener = UnixListener::bind(&socket).unwrap();
        rhebok::contexts::embedding::local_model::server::serve(
            listener,
            Box::new(FakeGemma),
            rhebok::contexts::embedding::local_model::server::ServeOptions {
                model_id: GEMMA.to_string(),
                idle: Duration::from_secs(30),
            },
        )
    });
    let begun = Instant::now();
    let out = s.run(&["search", "connection", "pooler", "sessions"], "");
    let elapsed = begun.elapsed();
    wait_for(Duration::from_secs(5), || s.socket().exists());
    ask_to_exit(&s.socket());
    server.join().unwrap().unwrap();
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(!err.contains("retrieval unavailable"), "{err}");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("Pooling"),
        "{out:?}"
    );
    assert!(elapsed >= Duration::from_millis(1500), "{elapsed:?}");
}

#[test]
fn a_memory_save_waits_for_an_embed_process_that_is_still_loading() {
    let s = indexed("local");
    s.place_model_files();
    std::fs::write(s.marker(), "0").unwrap();
    let socket = s.socket();
    let server = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        let listener = UnixListener::bind(&socket).unwrap();
        rhebok::contexts::embedding::local_model::server::serve(
            listener,
            Box::new(FakeGemma),
            rhebok::contexts::embedding::local_model::server::ServeOptions {
                model_id: GEMMA.to_string(),
                idle: Duration::from_secs(30),
            },
        )
    });
    let begun = Instant::now();
    let out = s.run(
        &[
            "memory", "add", "--kind", "lesson", "Never", "comment", "code", "unless", "asked.",
        ],
        "",
    );
    let elapsed = begun.elapsed();
    wait_for(Duration::from_secs(5), || s.socket().exists());
    ask_to_exit(&s.socket());
    server.join().unwrap().unwrap();
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(
        String::from_utf8_lossy(&out.stdout).starts_with("Saved lesson "),
        "{out:?}"
    );
    assert!(!err.contains("started it as"), "{err}");
    assert!(elapsed >= Duration::from_millis(1500), "{elapsed:?}");
}
