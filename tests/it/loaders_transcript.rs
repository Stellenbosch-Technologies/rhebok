use rhebok::loaders::transcript::TranscriptLoader;
use rhebok::shared::domain::model::SourceType;
use serde_json::json;

#[test]
fn one_document_per_session_with_project_metadata() {
    let l = TranscriptLoader::new("tests/fixtures/corpus/projects");
    let docs = l.load_all().unwrap();
    assert_eq!(docs.len(), 1);
    let d = &docs[0];
    assert_eq!(d.source_type, SourceType::Transcript);
    assert_eq!(d.meta["project"], "/Users/x/myapp");
}

#[test]
fn turns_render_as_markdown_with_role_headings() {
    let l = TranscriptLoader::new("tests/fixtures/corpus/projects");
    let d = &l.load_all().unwrap()[0];
    assert!(d.text.contains("## user"));
    assert!(d.text.contains("## assistant"));
    assert!(d.text.contains("why is the pooler dropping connections?"));
    assert!(d.text.contains("PgBouncer in transaction mode"));
}

#[test]
fn assistant_content_blocks_are_flattened_to_text() {
    let l = TranscriptLoader::new("tests/fixtures/corpus/projects");
    let d = &l.load_all().unwrap()[0];
    assert!(
        !d.text.contains("\"type\":\"text\""),
        "raw json must not leak into the index"
    );
}

#[test]
fn a_multi_line_command_and_a_short_output_are_indexed_in_full() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    let lines = [
        json!({ "message": { "role": "system", "content": "Session started." } }),
        json!({ "message": { "role": "assistant", "content": [
            { "type": "thinking", "thinking": "Where is the log?" }
        ] } }),
        json!({ "message": { "role": "assistant", "content": [
            { "type": "text", "text": "I'll read the log." },
            { "type": "tool_use", "name": "Bash", "input": { "command": "tail -n 2 nightly.log |\n  sort" } }
        ] } }),
        json!({ "message": { "role": "user", "content": [
            { "type": "tool_result", "content": [
                { "type": "text", "text": "disk full" },
                { "type": "text", "text": "job failed" }
            ] },
            { "type": "text", "text": "Check the alarm.\n" }
        ] } }),
    ];
    std::fs::write(&path, lines.map(|l| l.to_string()).join("\n")).unwrap();

    assert_eq!(
        TranscriptLoader::load_session(&path).unwrap().text,
        "## system (turn 1)\n\nSession started.\n\n\
         ## assistant (turn 2)\n\nI'll read the log.\n[tool: Bash tail -n 2 nightly.log |\n  sort]\n\n\
         ## user (turn 3)\n\n[result] disk full\njob failed\nCheck the alarm.\n\n"
    );
}

#[test]
fn what_the_user_types_when_refusing_a_command_is_indexed_in_its_place() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    let refusal = "The user doesn't want to proceed with this tool use. To tell you how to proceed, the user said:\nUse staging.\nNever touch production.";
    let line = json!({ "toolDenialKind": "user-rejected", "message": { "role": "user", "content": [
        { "type": "tool_result", "is_error": true, "content": refusal },
        { "type": "tool_result", "content": "Skipped." }
    ] } });
    std::fs::write(&path, line.to_string()).unwrap();

    assert_eq!(
        TranscriptLoader::load_session(&path).unwrap().text,
        format!("## user (turn 1)\n\n[result] {refusal}\n[result] Skipped.\n\n")
    );
}

#[test]
fn a_skill_the_agent_loaded_is_indexed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    let line = json!({
        "isMeta": true,
        "sourceToolUseID": "toolu_1",
        "message": { "role": "user", "content": [
            { "type": "text", "text": "# Debugging\n\nFind the cause first." },
            { "type": "text", "text": "## Rules\n\nNever guess." }
        ] }
    });
    std::fs::write(&path, line.to_string()).unwrap();

    assert_eq!(
        TranscriptLoader::load_session(&path).unwrap().text,
        "## user (turn 1)\n\n# Debugging\n\nFind the cause first.\n## Rules\n\nNever guess.\n\n"
    );
}

#[test]
fn urls_and_bare_tokens_do_not_become_phantom_file_mentions() {
    // These become MENTIONS graph edges. A URL fragment or a stray "1.rs" in
    // prose creates an Entity node for a file that does not exist, and graph
    // expansion then pulls unrelated material into results.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    let text =
        "See src/db/pool.rs and 1.rs, version 1.2.3, https://example.com/index.js, Cargo.lock";
    std::fs::write(
        &path,
        format!(r#"{{"type":"user","message":{{"role":"user","content":"{text}"}},"cwd":"/x"}}"#),
    )
    .unwrap();

    let doc = TranscriptLoader::load_session(&path).unwrap();
    let files: Vec<String> = doc.meta["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();

    assert!(files.contains(&"src/db/pool.rs".to_string()));
    assert!(
        files.contains(&"Cargo.lock".to_string()),
        "real files must still match"
    );
    assert!(
        !files.iter().any(|f| f.contains("example.com")),
        "url leaked in as a file"
    );
    assert!(
        !files.contains(&"1.rs".to_string()),
        "bare numeric stem is not a file reference"
    );
    assert!(
        !files.iter().any(|f| f.starts_with("1.2")),
        "version string is not a file"
    );
}

#[test]
fn scheme_less_hosts_are_not_mistaken_for_source_files() {
    // `docs.rs` appears constantly in Rust transcripts and looks exactly like a
    // source filename. A bare `example.com/index.js` has the same shape as a path.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    let text = "see example.com/index.js and docs.rs/serde/latest and www.foo.org/bar.py \
                but keep src/main.rs and main.rs and README.md";
    std::fs::write(
        &path,
        format!(r#"{{"type":"user","message":{{"role":"user","content":"{text}"}},"cwd":"/x"}}"#),
    )
    .unwrap();

    let doc = TranscriptLoader::load_session(&path).unwrap();
    let files: Vec<String> = doc.meta["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();

    assert!(!files.iter().any(|f| f.contains("example.com")));
    assert!(
        !files.contains(&"docs.rs".to_string()),
        "docs.rs is a website, not a source file"
    );
    assert!(!files.iter().any(|f| f.contains("foo.org")));
    // Real references, including a bare filename, must survive.
    assert!(files.contains(&"src/main.rs".to_string()));
    assert!(files.contains(&"main.rs".to_string()));
    assert!(files.contains(&"README.md".to_string()));
}

#[test]
fn file_paths_mentioned_are_captured_for_graph_edges() {
    let l = TranscriptLoader::new("tests/fixtures/corpus/projects");
    let d = &l.load_all().unwrap()[0];
    let files: Vec<String> = d.meta["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert!(files.contains(&"src/db/pool.rs".to_string()));
}
