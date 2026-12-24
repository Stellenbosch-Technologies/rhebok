use crate::common;

use assert_cmd::Command;
use rhebok::shared::domain::hit::Successor;
use rhebok::shared::domain::model::{Document, SourceType};

struct Vault {
    _dir: tempfile::TempDir,
    db: std::path::PathBuf,
    cfg: std::path::PathBuf,
    notes: std::path::PathBuf,
}

fn indexed_vault() -> Vault {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("notes")).unwrap();
    let notes = dir.path().join("notes").canonicalize().unwrap();
    std::fs::write(
        notes.join("old.md"),
        "---\nid: ADR-4\ntitle: Ant for the build\nstatus: superseded\nsuperseded-by: ADR-5\n---\n\n\
         # Ant for the build\n\nAnt builds our code and defines the machines.",
    )
    .unwrap();
    std::fs::write(
        notes.join("new.md"),
        "---\nid: ADR-5\ntitle: Gradle for the build\nstatus: accepted\nsupersedes: ADR-4\n---\n\n\
         # Gradle for the build\n\nGradle replaced the old build tool for every service.",
    )
    .unwrap();
    std::fs::write(
        notes.join("orphan.md"),
        "---\ntitle: Make for the build\nstatus: superseded\n---\n\n\
         # Make for the build\n\nMake builds our code from a single makefile.",
    )
    .unwrap();

    let ollama = common::fake_ollama();
    let cfg = dir.path().join("config.toml");
    std::fs::write(
        &cfg,
        format!(
            "index_transcripts = false\nsources = [\"{}\"]\n\n\
             [hook]\nquality = 1\nthreshold = 0.0\nmax_tokens = 4000\n\n\
             [embed]\nollama_url = \"{ollama}\"\n",
            notes.display()
        ),
    )
    .unwrap();
    let db = dir.path().join("db");
    Command::cargo_bin("rhebok")
        .unwrap()
        .env("RHEBOK_DB", &db)
        .env("RHEBOK_CONFIG", &cfg)
        .arg("index")
        .assert()
        .success();
    Vault {
        _dir: dir,
        db,
        cfg,
        notes,
    }
}

fn uri_of(v: &Vault, name: &str) -> String {
    format!("file://{}", v.notes.join(name).display())
}

fn hook_context(v: &Vault, prompt: &str) -> String {
    let out = Command::cargo_bin("rhebok")
        .unwrap()
        .env("RHEBOK_DB", &v.db)
        .env("RHEBOK_CONFIG", &v.cfg)
        .args(["hook", "prompt"])
        .write_stdin(serde_json::json!({ "prompt": prompt }).to_string())
        .output()
        .unwrap();
    assert!(out.status.success());
    let reply: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "the hook printed no JSON ({e}); stdout {:?}, stderr {:?}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    reply["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap_or_else(|| panic!("no additionalContext in {reply}"))
        .to_string()
}

fn entry_linking<'a>(context: &'a str, uri: &str) -> &'a str {
    context
        .split("\n\n")
        .find(|e| {
            e.lines()
                .next()
                .is_some_and(|link| link.ends_with(&format!("]({uri})")))
        })
        .unwrap_or_else(|| panic!("{uri} was not injected: {context}"))
}

fn search_json(v: &Vault, query: &str) -> Vec<serde_json::Value> {
    let out = Command::cargo_bin("rhebok")
        .unwrap()
        .env("RHEBOK_DB", &v.db)
        .env("RHEBOK_CONFIG", &v.cfg)
        .args(["search", query, "--quality", "1", "--json"])
        .output()
        .unwrap();
    let reply: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    reply["results"].as_array().cloned().unwrap_or_default()
}

fn result_for<'a>(results: &'a [serde_json::Value], uri: &str) -> &'a serde_json::Value {
    results
        .iter()
        .find(|r| r["uri"] == uri)
        .unwrap_or_else(|| panic!("{uri} was not retrieved: {results:?}"))
}

#[test]
fn the_hook_names_the_replacement_of_a_superseded_note_before_its_text() {
    let v = indexed_vault();
    let context = hook_context(&v, "ant builds our code and defines the machines");

    let old = uri_of(&v, "old.md");
    let new = uri_of(&v, "new.md");
    let entry = entry_linking(&context, &old);
    assert_eq!(
        entry.lines().nth(1),
        Some(format!("(superseded by [Gradle for the build]({new}))").as_str()),
        "the label sits on the line after the link, before the excerpt the budget may cut: {entry}"
    );
}

#[test]
fn the_hook_marks_a_superseded_note_whose_replacement_is_unknown() {
    let v = indexed_vault();
    let context = hook_context(&v, "make builds our code from a single makefile");

    let orphan = uri_of(&v, "orphan.md");
    let entry = entry_linking(&context, &orphan);
    assert_eq!(entry.lines().nth(1), Some("(superseded)"), "{entry}");
}

#[test]
fn the_hook_adds_no_label_to_a_current_note() {
    let v = indexed_vault();
    let context = hook_context(&v, "gradle replaced the old build tool for every service");

    let new = uri_of(&v, "new.md");
    let entry = entry_linking(&context, &new);
    assert!(
        !entry.contains("(superseded"),
        "a current note carries no label: {entry}"
    );
}

#[test]
fn search_json_reports_whether_a_hit_is_superseded_and_by_what() {
    let v = indexed_vault();
    let results = search_json(&v, "builds our code");

    let old = result_for(&results, &uri_of(&v, "old.md"));
    assert_eq!(old["superseded"], true);
    assert_eq!(
        old["superseded_by"],
        serde_json::json!({ "title": "Gradle for the build", "uri": uri_of(&v, "new.md") })
    );

    let orphan = result_for(&results, &uri_of(&v, "orphan.md"));
    assert_eq!(orphan["superseded"], true);
    assert!(orphan["superseded_by"].is_null());
}

#[test]
fn a_superseded_note_is_not_demoted_by_default() {
    let v = indexed_vault();
    let results = search_json(&v, "ant builds our code and defines the machines");
    let old = result_for(&results, &uri_of(&v, "old.md"));
    let unweighted = std::fs::read_to_string(&v.cfg).unwrap();
    let off = v.cfg.with_file_name("explicit.toml");
    std::fs::write(&off, format!("{unweighted}\n[weights]\nsuperseded = 1.0\n")).unwrap();
    let explicit = Command::cargo_bin("rhebok")
        .unwrap()
        .env("RHEBOK_DB", &v.db)
        .env("RHEBOK_CONFIG", &off)
        .args([
            "search",
            "ant builds our code and defines the machines",
            "--quality",
            "1",
            "--json",
        ])
        .output()
        .unwrap();
    let explicit: serde_json::Value = serde_json::from_slice(&explicit.stdout).unwrap();
    let explicit = explicit["results"].as_array().cloned().unwrap();
    let undemoted = result_for(&explicit, &uri_of(&v, "old.md"));
    assert_eq!(
        old["relevance"], undemoted["relevance"],
        "the label tells the reader; the shipped weight no longer hides the note"
    );
}

#[test]
fn the_replacement_is_found_from_either_end_of_the_relation() {
    let (_d, idx, _calls) = common::setup();
    let dead = Document::new(
        SourceType::Markdown,
        "file:///dead.md",
        "Dead",
        "# Dead\n\nold",
    );
    let live = Document::new(
        SourceType::Markdown,
        "file:///live.md",
        "Live",
        "# Live\n\nnew",
    );
    let other = Document::new(
        SourceType::Markdown,
        "file:///other.md",
        "Other",
        "# Other\n\nx",
    );
    idx.index_documents(&[dead.clone(), live.clone(), other.clone()])
        .unwrap();
    idx.store()
        .link_documents(&live.id, &dead.id, "supersedes")
        .unwrap();

    let rows = idx.store().all_rows_for_pack().unwrap();
    let successor_of = |doc_id: &str| {
        rows.iter()
            .find(|(r, _)| r.doc_id == doc_id)
            .map(|(r, _)| r.superseded_by.clone())
            .unwrap()
    };
    assert_eq!(
        successor_of(&dead.id),
        Some(Successor {
            title: "Live".into(),
            uri: "file:///live.md".into()
        }),
        "a `supersedes` written only on the live record still names it"
    );
    assert_eq!(successor_of(&live.id), None);
    assert_eq!(successor_of(&other.id), None);
}

#[test]
fn a_declared_superseded_by_wins_over_a_conflicting_supersedes() {
    let (_d, idx, _calls) = common::setup();
    let dead = Document::new(
        SourceType::Markdown,
        "file:///dead.md",
        "Dead",
        "# Dead\n\nold",
    );
    let named = Document::new(
        SourceType::Markdown,
        "file:///named.md",
        "Named",
        "# N\n\na",
    );
    let claimant = Document::new(
        SourceType::Markdown,
        "file:///claim.md",
        "Claimant",
        "# C\n\nb",
    );
    idx.index_documents(&[dead.clone(), named.clone(), claimant.clone()])
        .unwrap();
    idx.store()
        .link_documents(&claimant.id, &dead.id, "supersedes")
        .unwrap();
    idx.store()
        .link_documents(&dead.id, &named.id, "superseded-by")
        .unwrap();

    let rows = idx.store().all_rows_for_pack().unwrap();
    let successor = rows
        .iter()
        .find(|(r, _)| r.doc_id == dead.id)
        .and_then(|(r, _)| r.superseded_by.clone());
    assert_eq!(
        successor.map(|s| s.title),
        Some("Named".to_string()),
        "the retired record's own `superseded-by` is the author's statement about it"
    );
}
