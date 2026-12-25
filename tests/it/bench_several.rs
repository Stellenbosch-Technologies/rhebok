use std::path::Path;

fn the_word_xylophone_points_elsewhere(text: &str) -> Vec<f32> {
    std::thread::sleep(std::time::Duration::from_millis(3));
    let mut v = vec![0.0; 512];
    v[usize::from(text.contains("xylophone"))] = 1.0;
    v
}

fn rhebok(dir: &Path, command: &str) -> std::process::Output {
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
    output
}

fn indexed_notes(dir: &Path) -> impl Fn(&str) -> String {
    let notes = dir.join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    let notes = std::fs::canonicalize(notes).unwrap();
    for name in ["one", "two", "three", "four", "five", "six"] {
        std::fs::write(
            notes.join(format!("{name}.md")),
            format!("# Note {name}\n\nSessions are pooled in place {name}."),
        )
        .unwrap();
    }
    std::fs::write(
        notes.join("music.md"),
        "# Music\n\nThe xylophone is in the hall.",
    )
    .unwrap();
    let ollama = crate::common::fake_ollama_embedding(the_word_xylophone_points_elsewhere);
    std::fs::write(
        dir.join("config.toml"),
        format!(
            "index_transcripts = false\nsources = [\"{}\"]\n[embed]\nollama_url = \"{ollama}\"\n\
             [budget_ms]\nbalanced = 1\nthorough = 0\nexhaustive = 0\n",
            notes.display()
        ),
    )
    .unwrap();
    rhebok(dir, "index");
    move |name| format!("file://{}", notes.join(format!("{name}.md")).display())
}

#[test]
fn bench_scores_questions_that_need_several_notes_in_their_own_table() {
    let dir = tempfile::tempdir().unwrap();
    let uri = indexed_notes(dir.path());
    let several = |query: &str, uris: [String; 2]| {
        format!(
            "[[case]]\nquery = \"{query}\"\nexpect_all = [\"{}\", \"{}\"]\n",
            uris[0], uris[1]
        )
    };
    std::fs::write(
        dir.path().join("golden.toml"),
        [
            several("where do sessions live", [uri("one"), uri("two")]),
            several("what sits beside the pool", [uri("one"), uri("music")]),
            format!(
                "[[case]]\nquery = \"where is the xylophone\"\nexpect = \"{}\"\n",
                uri("music")
            ),
        ]
        .join("\n"),
    )
    .unwrap();

    let output = rhebok(dir.path(), "bench");
    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(printed.contains("every note found, of 2"), "{printed}");

    let report =
        rhebok::contexts::evaluation::bench::read_report_at(&dir.path().join("bench-latest.json"))
            .expect("a report");
    for tier in &report.tiers {
        assert_eq!(
            tier.recall_at_5, 1.0,
            "a question that needs several notes must not move recall: {tier:?}"
        );
    }
    assert_eq!(report.several.len(), 6, "{:?}", report.several);
    for row in &report.several {
        let missing: &[String] = if row.query == "where do sessions live" {
            &[]
        } else {
            &[uri("music")]
        };
        assert_eq!(row.missing_today, missing, "{row:?}");
        assert!(row.missing_more_direct.is_empty(), "{row:?}");
        assert_eq!(row.more_direct, 1, "{row:?}");
        assert_eq!(row.incomplete, row.tier == "balanced", "{row:?}");
    }
}

#[test]
fn bench_prints_no_several_table_when_no_question_needs_one() {
    let dir = tempfile::tempdir().unwrap();
    let uri = indexed_notes(dir.path());
    std::fs::write(
        dir.path().join("golden.toml"),
        format!(
            "[[case]]\nquery = \"where is the xylophone\"\nexpect = \"{}\"\n",
            uri("music")
        ),
    )
    .unwrap();
    let output = rhebok(dir.path(), "bench");
    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(!printed.contains("several notes"), "{printed}");
}
