use crate::common;
use rhebok::shared::domain::session_agent::SessionAgent;

use crate::common::memory::{distill_pending_at, distill_session_at, forget_at, list_at};
use rhebok::contexts::corpus::loaders::transcript::SessionRoots;
use rhebok::contexts::memory::{
    build_prompt, candidates, distill_input, DistillReport, Filter, Known, MemoryKind, Outcome,
};
use rhebok::shared::domain::config::Config;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn fixture_root() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let projects = dir.path().join("projects").join("-Users-x-repo");
    std::fs::create_dir_all(&projects).unwrap();
    let dst = projects.join("11111111-2222-3333-4444-555555555555.jsonl");
    std::fs::copy("tests/fixtures/distill/finished.jsonl", &dst).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(5 * 3600);
    std::fs::File::options()
        .write(true)
        .open(&dst)
        .unwrap()
        .set_modified(old)
        .unwrap();
    (dir, dst)
}

fn roots(dir: &Path) -> SessionRoots {
    SessionRoots {
        claude_code: dir.join("projects"),
        codex: dir.join("codex").join("sessions"),
    }
}

fn cfg(url: &str) -> Config {
    let mut c = Config::default();
    c.embed.ollama_url = url.into();
    c.embed.dimensions = 512;
    c
}

#[test]
fn distill_input_keeps_typed_turns_and_drops_tool_noise() {
    let md = "## user (turn 1)\n\nPlease fix the pack.\n\n## assistant (turn 2)\n\nI'll add a guard.\n[tool: Read src/pack/mod.rs]\n\n## user (turn 3)\n\n<command-name>compact</command-name>\nActual text after the command.\n[result] pub fn build…\n\n## assistant (turn 4)\n\n<rhebok-context>\nstuff\n</rhebok-context>\nDone: the guard is in.\n\n## user (turn 5)\n\n<command-args>\nThis text after an unmatched open tag must not survive.\n";
    let input = distill_input(md);
    assert!(input.contains("Please fix the pack."));
    assert!(input.contains("Done: the guard is in."));
    assert!(input.contains("Actual text after the command."));
    assert!(!input.contains("[tool:"));
    assert!(!input.contains("[result]"));
    assert!(!input.contains("rhebok-context"));
    assert!(
        !input.contains("compact"),
        "text between an open and close command span must not survive: {input}"
    );
    assert!(
        !input.contains("command-name"),
        "neither the open nor the close tag may leak: {input}"
    );
    assert!(
        !input.contains("must not survive"),
        "an unmatched open tag must drop the rest of its turn, exactly like <rhebok-context>: {input}"
    );
    let huge = format!("## user (turn 1)\n\n{}\n\n", "a".repeat(50_000));
    assert!(distill_input(&huge).len() <= 12_200);
    assert!(build_prompt("x").contains("NOTHING"));
}

#[test]
fn one_episode_per_finished_session_and_a_rerun_writes_nothing() {
    let (dir, path) = fixture_root();
    let url = common::fake_ollama_generate(
        "- Made Pack::build refuse a mixed set of vectors.\n- Decided against sparse usearch support.",
    );
    let root = dir.path().join("memory");
    let c = cfg(&url);
    let report = distill_pending_at(&root, &c, &roots(dir.path()), 5, false).unwrap();
    assert_eq!(report.candidates, 1);
    assert_eq!(report.distilled, 1);
    let eps = list_at(
        &root,
        &Filter {
            kind: Some(MemoryKind::Episode),
            project: None,
        },
    )
    .unwrap();
    assert_eq!(eps.len(), 1);
    assert!(eps[0].text.contains("mixed set of vectors"));
    assert_eq!(eps[0].facts.project.as_deref(), Some("/Users/x/repo"));
    assert!(eps[0]
        .facts
        .session
        .as_deref()
        .unwrap()
        .ends_with("555555555555.jsonl"));
    assert_eq!(eps[0].id, "11111111-2222-3333-4444-555555555555");
    let again = distill_pending_at(&root, &c, &roots(dir.path()), 5, false).unwrap();
    assert_eq!(again.candidates, 0);
    assert_eq!(again.distilled, 0);
    let _ = path;
}

#[test]
fn a_grown_transcript_replaces_its_episode_in_place() {
    let (dir, path) = fixture_root();
    let url = common::fake_ollama_generate("- First summary.");
    let root = dir.path().join("memory");
    distill_pending_at(&root, &cfg(&url), &roots(dir.path()), 5, false).unwrap();
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    use std::io::Write;
    writeln!(
        f,
        r#"{{"cwd":"/Users/x/repo","timestamp":"2026-09-01T11:00:00Z","message":{{"role":"user","content":"And also add a test please."}}}}"#
    )
    .unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(5 * 3600);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let url2 = common::fake_ollama_generate("- Second summary with the test.");
    let report = distill_pending_at(&root, &cfg(&url2), &roots(dir.path()), 5, false).unwrap();
    assert_eq!(report.distilled, 1);
    let eps = list_at(
        &root,
        &Filter {
            kind: Some(MemoryKind::Episode),
            project: None,
        },
    )
    .unwrap();
    assert_eq!(eps.len(), 1);
    assert!(eps[0].text.contains("Second summary"));
}

#[test]
fn young_transcripts_nothing_answers_and_the_batch_cap_are_respected() {
    let (dir, path) = fixture_root();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(std::time::SystemTime::now())
        .unwrap();
    let url = common::fake_ollama_generate("- Should not be reached.");
    let root = dir.path().join("memory");
    let report = distill_pending_at(&root, &cfg(&url), &roots(dir.path()), 5, false).unwrap();
    assert_eq!(report.candidates, 0);

    let (dir, _) = fixture_root();
    let url = common::fake_ollama_generate("NOTHING");
    let root = dir.path().join("memory");
    let report = distill_pending_at(&root, &cfg(&url), &roots(dir.path()), 5, false).unwrap();
    assert_eq!(report.candidates, 1);
    assert_eq!(report.distilled, 0);
    assert!(list_at(&root, &Filter::default()).unwrap().is_empty());

    let (dir, path) = fixture_root();
    let second = path.with_file_name("22222222-2222-3333-4444-555555555555.jsonl");
    std::fs::copy(&path, &second).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(5 * 3600);
    std::fs::File::options()
        .write(true)
        .open(&second)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let url = common::fake_ollama_generate("- A summary.");
    let root = dir.path().join("memory");
    let mut batch_cfg = cfg(&url);
    batch_cfg.memory.duplicate_similarity = 1.5;
    let report = distill_pending_at(&root, &batch_cfg, &roots(dir.path()), 1, false).unwrap();
    assert_eq!(report.candidates, 2);
    assert_eq!(report.distilled, 1);
}

#[test]
fn a_fresh_query_marker_skips_the_automatic_run_and_a_dead_ollama_latches() {
    let (dir, _) = fixture_root();
    let root = dir.path().join("memory");
    let db = dir.path().join("db");
    std::fs::create_dir_all(&db).unwrap();
    let marker = rhebok::contexts::corpus::QueryPriority::announce(&db);
    let mut c = cfg("http://127.0.0.1:1");
    c.memory.distill_idle_secs = 60;
    let report =
        crate::common::memory::distill_pending_with(&root, &c, &roots(dir.path()), &db, 5, true)
            .unwrap();
    assert!(report.skipped_idle);
    assert_eq!(report.distilled, 0);
    drop(marker);
    let report =
        crate::common::memory::distill_pending_with(&root, &c, &roots(dir.path()), &db, 5, true)
            .unwrap();
    assert!(!report.skipped_idle);
    assert!(report.latched.is_some(), "a connection error must latch");
    assert_eq!(report.distilled, 0);
}

#[test]
fn a_matching_source_stamp_skips_reparsing_even_when_the_stored_hash_is_wrong() {
    let (dir, path) = fixture_root();
    let meta = std::fs::metadata(&path).unwrap();
    let secs = meta
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let stamp = format!("{secs}:{}", meta.len());
    let uri = format!(
        "claude-session://{}",
        path.canonicalize().unwrap().display()
    );
    let mut known = HashMap::new();
    known.insert(
        uri,
        Known {
            source_hash: "not-the-real-hash".into(),
            created: 0,
            source_stamp: Some(stamp),
        },
    );
    let found = candidates(
        &[(
            SessionAgent::ClaudeCode,
            dir.path().join("projects").as_path(),
        )],
        3.0,
        &[known],
    )
    .unwrap();
    assert!(
        found.is_empty(),
        "a matching source_stamp must skip load_session before the (wrong) stored hash is ever consulted"
    );
}

#[test]
fn a_summary_cut_off_at_the_token_cap_is_never_saved() {
    let (dir, path) = fixture_root();
    let url = common::fake_ollama_generate_reply(serde_json::json!({
        "response": "We are given a session log. The task is to write 3 to",
        "done_reason": "length",
    }));
    let root = dir.path().join("memory");
    let err = distill_session_at(&root, &cfg(&url), &path).unwrap_err();
    assert!(format!("{err:#}").contains("token limit"), "{err:#}");
    assert!(list_at(&root, &Filter::default()).unwrap().is_empty());
}

#[test]
fn distill_session_targets_one_transcript() {
    let (dir, path) = fixture_root();
    let url = common::fake_ollama_generate("- Just this one.");
    let root = dir.path().join("memory");
    let out = distill_session_at(&root, &cfg(&url), &path).unwrap();
    assert!(matches!(out, Outcome::Saved { .. }), "{out:?}");
    let _ = Path::new("");
}

fn ollama_without_the_model() -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut buf = [0u8; 65536];
            let _ = stream.read(&mut buf);
            let body = r#"{"error":"model \"qwen3:4b-instruct\" not found, try pulling it first"}"#;
            let _ = write!(
                stream,
                "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
        }
    });
    format!("http://{addr}")
}

#[test]
fn a_distill_model_that_was_never_pulled_stops_the_run_with_the_fix() {
    let (dir, _) = fixture_root();
    let root = dir.path().join("memory");
    let c = cfg(&ollama_without_the_model());
    let report = distill_pending_at(&root, &c, &roots(dir.path()), 5, false).unwrap();
    assert_eq!(report.distilled, 0);
    let why = report
        .latched
        .expect("a missing model must stop the run, not be retried per session");
    let model = &c.memory.distill_model;
    assert!(why.contains(&format!("ollama pull {model}")), "{why}");
    assert!(why.contains("distill_episodes = false"), "{why}");
    let err = distill_session_at(&root, &c, &fixture_root().1).unwrap_err();
    assert!(
        err.downcast_ref::<rhebok::contexts::memory::DistillModelMissing>()
            .is_some(),
        "{err:#}"
    );
}

#[test]
fn the_distill_model_is_optional_and_wanted_only_when_distillation_runs() {
    use rhebok::contexts::installation::ollama::ollama_models;
    let on = Config::default();
    let wanted = ollama_models(&on);
    assert_eq!(
        wanted.optional,
        vec![on.memory.distill_model.clone()],
        "{wanted:?}"
    );
    assert!(
        !wanted.required.contains(&on.memory.distill_model),
        "{wanted:?}"
    );
    assert!(wanted.required.contains(&on.embed.model), "{wanted:?}");
    for off in [
        "[memory]\ndistill_episodes = false\n",
        "index_transcripts = false\n",
        "[memory]\nenabled = false\n",
    ] {
        let c: Config = toml::from_str(off).unwrap();
        assert!(
            !ollama_models(&c).all().contains(&c.memory.distill_model),
            "{off}: {:?}",
            ollama_models(&c)
        );
    }
}

fn make_quiet(path: &Path) {
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(5 * 3600);
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(old).unwrap();
}

fn add_a_second_session(first: &Path) {
    let second = first.with_file_name("22222222-2222-3333-4444-555555555555.jsonl");
    std::fs::copy(first, &second).unwrap();
    make_quiet(&second);
}

fn add_a_turn(path: &Path) {
    use std::io::Write;
    let turn = serde_json::json!({
        "cwd": "/Users/x/repo",
        "timestamp": "2026-09-01T11:00:00Z",
        "message": { "role": "user", "content": "And also add a test please." },
    });
    let mut file = std::fs::File::options().append(true).open(path).unwrap();
    writeln!(file, "{turn}").unwrap();
    drop(file);
    make_quiet(path);
}

fn distill_one(dir: &Path, cfg: &Config) -> DistillReport {
    distill_pending_at(&dir.join("memory"), cfg, &roots(dir), 1, false).unwrap()
}

fn episode_texts(dir: &Path) -> Vec<String> {
    let episodes = Filter {
        kind: Some(MemoryKind::Episode),
        project: None,
    };
    let listed = list_at(&dir.join("memory"), &episodes).unwrap();
    listed.into_iter().map(|m| m.text).collect()
}

fn ollama_with_a_server_error() -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let _ = stream.read(&mut [0u8; 65536]);
            let _ = write!(
                stream,
                "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
            );
        }
    });
    format!("http://{addr}")
}

#[test]
fn a_declined_session_is_not_a_candidate_again_so_the_next_one_is_distilled() {
    let (dir, path) = fixture_root();
    add_a_second_session(&path);
    let trivial = cfg(&common::fake_ollama_generate("NOTHING"));
    assert_eq!(distill_one(dir.path(), &trivial).distilled, 0);

    let summary = cfg(&common::fake_ollama_generate(
        "- The second session summary.",
    ));
    let report = distill_one(dir.path(), &summary);
    assert_eq!(
        report.candidates, 1,
        "the declined session must not be a candidate again"
    );
    assert_eq!(report.distilled, 1);
    assert_eq!(episode_texts(dir.path()), ["- The second session summary."]);
}

#[test]
fn a_near_duplicate_session_is_not_a_candidate_again() {
    let (dir, path) = fixture_root();
    add_a_second_session(&path);
    let same_summary = cfg(&common::fake_ollama_generate("- The same summary."));
    assert_eq!(distill_one(dir.path(), &same_summary).distilled, 1);
    let second = distill_one(dir.path(), &same_summary);
    assert_eq!((second.candidates, second.distilled), (1, 0));
    assert_eq!(distill_one(dir.path(), &same_summary).candidates, 0);
}

#[test]
fn a_declined_session_that_grows_is_a_candidate_again() {
    let (dir, path) = fixture_root();
    let trivial = cfg(&common::fake_ollama_generate("NOTHING"));
    distill_one(dir.path(), &trivial);
    assert_eq!(distill_one(dir.path(), &trivial).candidates, 0);

    add_a_turn(&path);
    let summary = cfg(&common::fake_ollama_generate("- Now there is a summary."));
    let report = distill_one(dir.path(), &summary);
    assert_eq!((report.candidates, report.distilled), (1, 1));
}

#[test]
fn a_session_with_an_episode_that_grows_and_is_declined_is_not_a_candidate_again() {
    for reply_after_it_grew in ["- First summary.", "NOTHING"] {
        let (dir, path) = fixture_root();
        let first = cfg(&common::fake_ollama_generate("- First summary."));
        assert_eq!(distill_one(dir.path(), &first).distilled, 1);

        add_a_turn(&path);
        let after = cfg(&common::fake_ollama_generate(reply_after_it_grew));
        let declined = distill_one(dir.path(), &after);
        assert_eq!((declined.candidates, declined.distilled), (1, 0));
        assert_eq!(
            distill_one(dir.path(), &after).candidates,
            0,
            "the episode of the shorter session must not hide that {reply_after_it_grew:?} declined it"
        );
        assert_eq!(episode_texts(dir.path()), ["- First summary."]);
    }
}

#[test]
fn a_connection_failure_is_not_recorded_so_the_next_run_retries_the_session() {
    let (dir, _) = fixture_root();
    let report = distill_one(dir.path(), &cfg("http://127.0.0.1:1"));
    assert!(report.latched.is_some());

    let summary = cfg(&common::fake_ollama_generate("- The session summary."));
    let report = distill_one(dir.path(), &summary);
    assert_eq!((report.candidates, report.distilled), (1, 1));
}

#[test]
fn a_server_error_is_not_recorded_so_the_next_run_retries_the_session() {
    let (dir, _) = fixture_root();
    let report = distill_one(dir.path(), &cfg(&ollama_with_a_server_error()));
    assert_eq!((report.candidates, report.distilled), (1, 0));
    assert!(report.latched.is_none(), "{report:?}");

    let summary = cfg(&common::fake_ollama_generate("- The session summary."));
    let report = distill_one(dir.path(), &summary);
    assert_eq!((report.candidates, report.distilled), (1, 1));
}

#[test]
fn a_session_cut_off_at_the_token_limit_waits_for_another_model() {
    let (dir, _) = fixture_root();
    let mut reasoning = cfg(&common::fake_ollama_generate_reply(serde_json::json!({
        "response": "We are given a session log. The task is to write 3 to",
        "done_reason": "length",
    })));
    reasoning.memory.distill_model = "a-reasoning-model".into();
    assert_eq!(distill_one(dir.path(), &reasoning).candidates, 1);
    assert_eq!(distill_one(dir.path(), &reasoning).candidates, 0);

    let instruct = cfg(&common::fake_ollama_generate("- The session summary."));
    let report = distill_one(dir.path(), &instruct);
    assert_eq!((report.candidates, report.distilled), (1, 1));
}

#[test]
fn disabled_memory_declines_no_session() {
    let (dir, _) = fixture_root();
    let mut summary = cfg(&common::fake_ollama_generate("- The session summary."));
    summary.memory.enabled = false;
    let report = distill_one(dir.path(), &summary);
    assert_eq!(report.distilled, 0);
    assert!(report.latched.unwrap().contains("disabled"));

    summary.memory.enabled = true;
    let report = distill_one(dir.path(), &summary);
    assert_eq!((report.candidates, report.distilled), (1, 1));
}

#[test]
fn a_reply_that_never_finished_is_not_a_verdict() {
    let (dir, _) = fixture_root();
    let unfinished = serde_json::json!({ "done": true });
    let unfinished = cfg(&common::fake_ollama_generate_reply(unfinished));
    let report = distill_one(dir.path(), &unfinished);
    assert_eq!((report.candidates, report.distilled), (1, 0));

    let summary = cfg(&common::fake_ollama_generate("- The session summary."));
    let report = distill_one(dir.path(), &summary);
    assert_eq!((report.candidates, report.distilled), (1, 1));
}

#[test]
fn a_finished_but_empty_reply_does_not_block_the_queue() {
    let (dir, _) = fixture_root();
    let empty = cfg(&common::fake_ollama_generate(""));
    assert_eq!(distill_one(dir.path(), &empty).candidates, 1);
    assert_eq!(distill_one(dir.path(), &empty).candidates, 0);
}

fn copy_into_another_project(session: &Path, project: &str, file_name: &str) -> PathBuf {
    let folder = session.parent().unwrap().with_file_name(project);
    std::fs::create_dir_all(&folder).unwrap();
    let copy = folder.join(file_name);
    std::fs::copy(session, &copy).unwrap();
    make_quiet(&copy);
    copy
}

#[test]
fn two_sessions_with_one_file_name_do_not_block_the_one_after_them() {
    let (dir, path) = fixture_root();
    let same_name = path.file_name().unwrap().to_str().unwrap();
    let twin = copy_into_another_project(&path, "-Users-x-worktree", same_name);
    add_a_turn(&twin);
    let last = "33333333-2222-3333-4444-555555555555";
    copy_into_another_project(&path, "-Users-z", &format!("{last}.jsonl"));

    for reply in [
        "- Alpha fixed the parser.",
        "- Beta rewrote the deployment.",
        "- Gamma tuned the database.",
    ] {
        let mut summary = cfg(&common::fake_ollama_generate(reply));
        summary.memory.duplicate_similarity = 1.5;
        assert_eq!(distill_one(dir.path(), &summary).distilled, 1, "{reply}");
    }
    let after = distill_one(dir.path(), &cfg(&common::fake_ollama_generate("NOTHING")));
    assert_eq!(after.candidates, 0, "every session had its turn");
    let texts = episode_texts(dir.path());
    assert!(
        texts.contains(&"- Gamma tuned the database.".to_string()),
        "{texts:?}"
    );
}

#[test]
fn a_session_whose_episode_is_gone_is_a_candidate_again() {
    let (dir, _) = fixture_root();
    let summary = cfg(&common::fake_ollama_generate("- The session summary."));
    assert_eq!(distill_one(dir.path(), &summary).distilled, 1);
    assert_eq!(distill_one(dir.path(), &summary).candidates, 0);

    let id = "11111111-2222-3333-4444-555555555555";
    forget_at(&dir.path().join("memory"), &summary, id).unwrap();
    assert_eq!(distill_one(dir.path(), &summary).candidates, 1);
}
