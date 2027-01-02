use rhebok::contexts::embedding::reranker_server::MODEL;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

const UNUSED_ADDRESS: &str = "http://127.0.0.1:1";

fn machine_with_a_fake_llama_server(config: &str) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let program = home.path().join("llama-server");
    std::fs::write(
        &program,
        format!(
            "#!/bin/sh\necho \"$@\" > '{}/asked'\n",
            home.path().display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let models = home.path().join("models/bge-reranker-v2-m3");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::File::create(models.join(MODEL.local))
        .unwrap()
        .set_len(MODEL.bytes)
        .unwrap();
    std::fs::write(
        home.path().join("config.toml"),
        format!(
            "sources = []\nindex_transcripts = false\n\
             [embed]\nollama_url = \"{UNUSED_ADDRESS}\"\nstart_ollama = false\n{config}"
        ),
    )
    .unwrap();
    home
}

fn rhebok(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rhebok"))
        .args(args)
        .env("HOME", home)
        .env("PATH", format!("{}:/usr/bin:/bin", home.display()))
        .env("RHEBOK_DB", home.join("db"))
        .env("RHEBOK_CONFIG", home.join("config.toml"))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap()
}

fn asked_within(home: &Path, limit: Duration) -> Option<String> {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        match std::fs::read_to_string(home.join("asked")) {
            Ok(asked) if asked.ends_with('\n') => return Some(asked),
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    None
}

#[test]
fn a_new_session_starts_the_reranker_rhebok_runs() {
    let home = machine_with_a_fake_llama_server(&format!(
        "[rerank]\nurl = \"{UNUSED_ADDRESS}\"\nstart_server = true\n"
    ));
    rhebok(home.path(), &["hook", "session-start"]);
    let asked = asked_within(home.path(), Duration::from_secs(10)).expect("nothing was started");
    assert!(asked.contains(MODEL.local), "{asked}");
}

#[test]
fn a_new_session_leaves_somebody_else_s_reranker_alone() {
    let home = machine_with_a_fake_llama_server(&format!("[rerank]\nurl = \"{UNUSED_ADDRESS}\"\n"));
    rhebok(home.path(), &["hook", "session-start"]);
    assert_eq!(asked_within(home.path(), Duration::from_secs(1)), None);
}

#[test]
fn turning_the_reranker_off_clears_its_settings() {
    let home = machine_with_a_fake_llama_server(&format!(
        "[rerank]\nurl = \"{UNUSED_ADDRESS}\"\nstart_server = true\n"
    ));
    let out = rhebok(home.path(), &["reranker", "off"]);
    assert!(out.status.success(), "{out:?}");
    let config = std::fs::read_to_string(home.path().join("config.toml")).unwrap();
    assert!(!config.contains("start_server"), "{config}");
    assert!(!config.contains("[rerank]\nurl"), "{config}");
}
