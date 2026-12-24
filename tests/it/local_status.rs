use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const GEMMA: &str = "embeddinggemma-2:270m-bf16-text";
const UNREACHABLE: &str = "http://127.0.0.1:1";

struct Scratch {
    dir: tempfile::TempDir,
}

impl Scratch {
    fn new(backend: &str) -> Scratch {
        let dir = tempfile::Builder::new()
            .prefix("r")
            .tempdir_in("/tmp")
            .unwrap();
        std::fs::create_dir_all(dir.path().join("data")).unwrap();
        std::fs::write(
            dir.path().join("config.toml"),
            format!(
                "index_transcripts = false\n\n[embed]\nollama_url = \"{UNREACHABLE}\"\nmodel = \"{GEMMA}\"\ndimensions = 512\nbackend = \"{backend}\"\n"
            ),
        )
        .unwrap();
        Scratch { dir }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn db(&self) -> PathBuf {
        self.path().join("data").join("db")
    }

    fn model_dir(&self) -> PathBuf {
        self.path()
            .join("data")
            .join("models")
            .join("embeddinggemma-2")
    }

    fn place_placeholder_model_files(&self) {
        std::fs::create_dir_all(self.model_dir()).unwrap();
        for file in rhebok::contexts::embedding::local_model::files::FILES {
            let sparse = std::fs::File::create(self.model_dir().join(file.local)).unwrap();
            sparse.set_len(file.bytes).unwrap();
        }
    }

    fn age(&self, name: &str, secs_ago: u64) {
        let file = std::fs::File::options()
            .write(true)
            .open(self.path().join("data").join(name))
            .unwrap();
        file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(secs_ago))
            .unwrap();
    }

    fn run(&self, args: &[&str], ort: &str) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rhebok"))
            .args(args)
            .env("RHEBOK_DB", self.db())
            .env("RHEBOK_CONFIG", self.path().join("config.toml"))
            .env("HOME", self.path())
            .env("CODEX_HOME", self.path().join("codex"))
            .env("ORT_DYLIB_PATH", ort)
            .env_remove("RHEBOK_EMBED_URL")
            .env_remove("RHEBOK_EMBED_MODEL")
            .env_remove("RHEBOK_EMBED_TOKEN")
            .output()
            .unwrap()
    }
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn present_runtime() -> String {
    let path = std::env::temp_dir().join("rhebok-local-status-fake-ort");
    std::fs::write(&path, b"").unwrap();
    path.display().to_string()
}

#[test]
fn status_names_the_local_backend_and_a_stopped_process() {
    let s = Scratch::new("local");
    s.place_placeholder_model_files();
    let runtime = present_runtime();
    let text = stdout(&s.run(&["status"], &runtime));
    assert!(
        text.contains(
            "embed:      local (embeddinggemma-2, process not running \u{2014} it starts with the next prompt)"
        ),
        "{text}"
    );
    assert!(text.contains("            model files: ok"), "{text}");
    assert!(
        text.contains(&format!("            onnx runtime: {runtime}")),
        "{text}"
    );
    assert!(
        text.contains("indexing:   decided at the next index (auto)"),
        "{text}"
    );
}

#[test]
fn status_says_how_to_install_a_missing_onnx_runtime() {
    let s = Scratch::new("local");
    s.place_placeholder_model_files();
    let text = stdout(&s.run(&["status"], "/nonexistent/libonnxruntime.dylib"));
    assert!(
        text.contains(&format!(
            "            onnx runtime: not found \u{2014} {}",
            rhebok::contexts::embedding::onnx::RUNTIME_INSTALL
        )),
        "{text}"
    );
    assert!(
        text.contains(&format!(
            "embed:      local (embeddinggemma-2, {})",
            rhebok::contexts::embedding::onnx::PROCESS_NEEDS_RUNTIME
        )),
        "{text}"
    );
    assert!(!text.contains("starts with the next prompt"), "{text}");
}

#[test]
fn status_says_a_data_folder_too_deep_for_the_socket_stops_the_process() {
    let s = Scratch::new("local");
    let deep = s
        .path()
        .join("d".repeat(rhebok::contexts::embedding::local_model::socket::MAX_SOCKET_PATH));
    let models = deep.join("models").join("embeddinggemma-2");
    std::fs::create_dir_all(&models).unwrap();
    for file in rhebok::contexts::embedding::local_model::files::FILES {
        std::fs::File::create(models.join(file.local))
            .unwrap()
            .set_len(file.bytes)
            .unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_rhebok"))
        .arg("status")
        .env("RHEBOK_DB", deep.join("db"))
        .env("RHEBOK_CONFIG", s.path().join("config.toml"))
        .env("HOME", s.path())
        .env("CODEX_HOME", s.path().join("codex"))
        .env("ORT_DYLIB_PATH", present_runtime())
        .env_remove("RHEBOK_EMBED_URL")
        .env_remove("RHEBOK_EMBED_MODEL")
        .env_remove("RHEBOK_EMBED_TOKEN")
        .output()
        .unwrap();
    let text = stdout(&out);
    assert!(text.contains("            model files: ok"), "{text}");
    assert!(
        text.contains(rhebok::contexts::embedding::local_model::socket::SOCKET_PATH_TOO_LONG),
        "{text}"
    );
    assert!(!text.contains("starts with the next prompt"), "{text}");
}

#[test]
fn status_names_missing_model_files_with_the_install_command() {
    let s = Scratch::new("local");
    let text = stdout(&s.run(&["status"], "/nonexistent/libonnxruntime.dylib"));
    assert!(
        text.contains(
            "            model files: the local embedding model file model.onnx is missing"
        ),
        "{text}"
    );
    assert!(
        text.contains("rhebok install --embed-backend local"),
        "{text}"
    );
}

#[test]
fn status_reports_a_fresh_load_failure_instead_of_promising_a_start() {
    let s = Scratch::new("local");
    s.place_placeholder_model_files();
    std::fs::write(
        s.path().join("data").join("db.efail"),
        "the model graph would not parse",
    )
    .unwrap();
    let text = stdout(&s.run(&["status"], "/nonexistent/libonnxruntime.dylib"));
    assert!(
        text.contains(
            "embed:      local (embeddinggemma-2, the embed process failed to load the model \u{2014} the model graph would not parse)"
        ),
        "{text}"
    );
    assert!(!text.contains("starts with the next prompt"), "{text}");
}

#[test]
fn status_never_starts_an_embed_process() {
    let s = Scratch::new("local");
    s.place_placeholder_model_files();
    let _ = s.run(&["status"], "/nonexistent/libonnxruntime.dylib");
    assert!(!s.path().join("data").join("db.eload").exists());
    assert!(!s.path().join("data").join("db.embed.sock").exists());
}

#[test]
fn the_json_status_carries_the_local_fields() {
    let s = Scratch::new("local");
    s.place_placeholder_model_files();
    let out = s.run(&["status", "--json"], "/nonexistent/libonnxruntime.dylib");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let embed = &json["embed"];
    assert_eq!(embed["backend"], "local", "{embed}");
    assert!(embed["server"].is_null(), "{embed}");
    assert!(embed["runtime"].is_null(), "{embed}");
    assert_eq!(embed["files"], "ok", "{embed}");
}

#[test]
fn the_ollama_backend_prints_no_local_lines() {
    let s = Scratch::new("ollama");
    let text = stdout(&s.run(&["status"], "/nonexistent/libonnxruntime.dylib"));
    assert!(
        text.contains(&format!("embed:      {UNREACHABLE} (ollama)")),
        "{text}"
    );
    assert!(!text.contains("model files:"), "{text}");
    assert!(!text.contains("onnx runtime:"), "{text}");
    assert!(!text.contains("indexing:"), "{text}");
}

#[test]
fn doctor_fails_missing_model_files_with_the_install_command() {
    let s = Scratch::new("local");
    let text = stdout(&s.run(&["doctor"], "/nonexistent/libonnxruntime.dylib"));
    assert!(
        text.contains("FAIL model files: the local embedding model file model.onnx is missing"),
        "{text}"
    );
    assert!(
        text.contains("rhebok install --embed-backend local"),
        "{text}"
    );
}

#[test]
fn doctor_reaches_the_local_checks_instead_of_returning_on_no_remote_endpoint() {
    let s = Scratch::new("local");
    s.place_placeholder_model_files();
    let out = s.run(&["doctor"], "/nonexistent/libonnxruntime.dylib");
    let text = stdout(&out);
    assert!(text.contains("FAIL model files:"), "{text}");
    assert!(text.contains("pinned checksum"), "{text}");
    assert!(text.contains("FAIL onnx runtime:"), "{text}");
    assert!(!text.contains("embedding on local ollama"), "{text}");
    assert!(!out.status.success(), "{text}");
}

#[test]
fn doctor_skips_agreement_without_ollama() {
    let s = Scratch::new("local");
    s.place_placeholder_model_files();
    let text = stdout(&s.run(&["doctor"], "/nonexistent/libonnxruntime.dylib"));
    assert!(
        text.contains("--   backend agreement: not checked"),
        "{text}"
    );
    assert!(text.contains("ollama is unreachable"), "{text}");
    assert!(!text.contains("FAIL backend agreement"), "{text}");
}

#[test]
fn doctor_on_the_ollama_backend_still_says_embedding_is_on_local_ollama() {
    let s = Scratch::new("ollama");
    let text = stdout(&s.run(&["doctor"], "/nonexistent/libonnxruntime.dylib"));
    assert!(text.contains("embedding on local ollama"), "{text}");
    assert!(!text.contains("model files:"), "{text}");
}

#[test]
fn status_reports_a_load_failure_however_old_it_is() {
    let s = Scratch::new("local");
    s.place_placeholder_model_files();
    std::fs::write(
        s.path().join("data").join("db.efail"),
        "the graph would not parse",
    )
    .unwrap();
    s.age("db.efail", 600);
    let text = stdout(&s.run(&["status"], "/nonexistent/libonnxruntime.dylib"));
    assert!(
        text.contains("failed to load the model \u{2014} the graph would not parse"),
        "{text}"
    );
    assert!(!text.contains("starts with the next prompt"), "{text}");
}

#[test]
fn status_says_a_retry_is_under_way_when_the_failure_predates_the_last_start() {
    let s = Scratch::new("local");
    s.place_placeholder_model_files();
    std::fs::write(
        s.path().join("data").join("db.efail"),
        "the graph would not parse",
    )
    .unwrap();
    std::fs::write(s.path().join("data").join("db.eload"), "").unwrap();
    s.age("db.efail", 600);
    let text = stdout(&s.run(&["status"], &present_runtime()));
    assert!(text.contains("it starts with the next prompt"), "{text}");
    assert!(!text.contains("failed to load"), "{text}");
}

#[test]
fn status_flags_a_truncated_model_file_without_reading_it() {
    let s = Scratch::new("local");
    s.place_placeholder_model_files();
    std::fs::write(s.model_dir().join("tokenizer.json"), b"{}").unwrap();
    let text = stdout(&s.run(&["status"], "/nonexistent/libonnxruntime.dylib"));
    assert!(
        text.contains("model files: the local embedding model file tokenizer.json is not the size it was pinned at"),
        "{text}"
    );
    assert!(!text.contains("checksum"), "{text}");
    assert!(!text.contains("model files: ok"), "{text}");
}
