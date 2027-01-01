use rhebok::contexts::evaluation::bench::{read_report_at, FirstResult};
use std::path::Path;

fn the_word_xylophone_points_elsewhere(text: &str) -> Vec<f32> {
    let mut v = vec![0.0; 512];
    v[usize::from(text.contains("xylophone"))] = 1.0;
    v
}

fn rhebok(dir: &Path, command: &str) -> String {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rhebok"))
        .arg(command)
        .env("RHEBOK_DB", dir.join("db"))
        .env("RHEBOK_CONFIG", dir.join("config.toml"))
        .env_remove("RHEBOK_GOLDEN")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{command}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn indexed_notes(dir: &Path, pool_notes: usize) -> impl Fn(&str) -> String {
    let notes = dir.join("notes");
    std::fs::create_dir_all(notes.join("hall")).unwrap();
    let notes = std::fs::canonicalize(notes).unwrap();
    for i in 0..pool_notes {
        std::fs::write(
            notes.join(format!("hall/pool{i:02}.md")),
            format!("# Pool {i}\n\nSessions are pooled in place {i}."),
        )
        .unwrap();
    }
    std::fs::write(
        notes.join("hall/music.md"),
        "# Music\n\nThe xylophone is in the hall.",
    )
    .unwrap();
    let ollama = crate::common::fake_ollama_embedding(the_word_xylophone_points_elsewhere);
    std::fs::write(
        dir.join("config.toml"),
        format!(
            "index_transcripts = false\nsources = [\"{}\"]\n[embed]\nollama_url = \"{ollama}\"\n\
             [budget_ms]\ninstant = 0\nfast = 0\nbalanced = 0\nthorough = 0\nexhaustive = 0\n",
            notes.display()
        ),
    )
    .unwrap();
    rhebok(dir, "index");
    move |name| format!("file://{}", notes.join(format!("hall/{name}.md")).display())
}

#[test]
fn bench_says_what_came_first_instead_of_the_answer_and_which_chunks_are_hubs() {
    let dir = tempfile::tempdir().unwrap();
    let uri = indexed_notes(dir.path(), 14);
    let case = |query: &str, expect: &str| {
        format!(
            "[[case]]\nquery = \"{query}\"\nexpect = \"{}\"\n",
            uri(expect)
        )
    };
    std::fs::write(
        dir.path().join("golden.toml"),
        [
            case("where is the xylophone", "music"),
            case("who tunes the xylophone", "pool03"),
            case("how old is the xylophone", "pool04"),
            case("what is the xylophone made of", "pool05"),
            "[[case]]\nquery = \"does the xylophone float\"\nexpect_none = true\n".to_string(),
        ]
        .join("\n"),
    )
    .unwrap();

    let printed = rhebok(dir.path(), "bench");
    assert!(
        printed.contains("the answer came first for 1 of 4 questions"),
        "{printed}"
    );
    assert!(printed.contains("15 of 15 chunks"), "{printed}");

    let report = read_report_at(&dir.path().join("bench-latest.json")).expect("a report");
    let kinds: Vec<(&str, FirstResult)> = report
        .first_results
        .iter()
        .map(|r| (r.query.as_str(), r.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("where is the xylophone", FirstResult::Answer),
            ("who tunes the xylophone", FirstResult::SameFolder),
            ("how old is the xylophone", FirstResult::SameFolder),
            ("what is the xylophone made of", FirstResult::SameFolder),
        ]
    );
    for row in &report.first_results {
        assert_eq!(row.first, Some(uri("music")), "{row:?}");
    }
    let hubs = report.hubs.expect("hubs were measured");
    assert_eq!(hubs.hubness.asked, 15);
    let music = hubs
        .crowding
        .iter()
        .find(|d| d.uri == uri("music"))
        .expect("the note crowds the questions it does not answer");
    assert_eq!(music.questions, 4, "three wrong answers and one negative");
}

#[test]
fn bench_on_a_handful_of_notes_says_there_are_too_few_to_have_hubs() {
    let dir = tempfile::tempdir().unwrap();
    let uri = indexed_notes(dir.path(), 3);
    std::fs::write(
        dir.path().join("golden.toml"),
        format!(
            "[[case]]\nquery = \"where is the xylophone\"\nexpect = \"{}\"\n",
            uri("music")
        ),
    )
    .unwrap();
    let printed = rhebok(dir.path(), "bench");
    assert!(printed.contains("hubs were not measured"), "{printed}");
    let report = read_report_at(&dir.path().join("bench-latest.json")).expect("a report");
    assert_eq!(report.hubs, None);
}
