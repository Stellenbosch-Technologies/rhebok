use rhebok::contexts::evaluation::bench::{
    answer_rank, chance_of, classify_first, recall_at_k_any, render_first_results, FirstResult,
    FirstResultRow, IndexedDocument,
};

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn first(uri: &str, answers: &[&str]) -> FirstResult {
    classify_first(uri, "markdown", &strings(answers))
}

fn document(uri: &str, source_type: &str, chunks: usize) -> IndexedDocument {
    IndexedDocument {
        uri: uri.into(),
        source_type: source_type.into(),
        chunks,
    }
}

fn row(query: &str, kind: FirstResult, answer_rank: Option<usize>) -> FirstResultRow {
    FirstResultRow {
        query: query.into(),
        first: (kind != FirstResult::Nothing).then(|| format!("file:///{query}.md")),
        source_type: (kind != FirstResult::Nothing).then(|| "markdown".to_string()),
        kind,
        answer_rank,
        hub: false,
    }
}

#[test]
fn any_acceptable_document_in_first_place_is_the_answer() {
    assert_eq!(
        first("file:///n/b.md", &["file:///n/a.md", "file:///n/b.md"]),
        FirstResult::Answer
    );
}

#[test]
fn a_neighbour_in_the_answers_own_folder_is_a_sibling() {
    assert_eq!(
        first("file:///n/db/mysql.md", &["file:///n/db/postgres.md"]),
        FirstResult::SameFolder
    );
}

#[test]
fn a_folder_name_that_only_starts_the_same_is_not_related() {
    assert_eq!(
        first("file:///n/database/x.md", &["file:///n/data/y.md"]),
        FirstResult::Elsewhere
    );
}

#[test]
fn a_note_up_to_two_folders_above_the_answer_is_above_and_a_third_is_not() {
    let answer = &["file:///v/a/b/c/answer.md"];
    assert_eq!(first("file:///v/a/b/x.md", answer), FirstResult::Above);
    assert_eq!(first("file:///v/a/x.md", answer), FirstResult::Above);
    assert_eq!(first("file:///v/x.md", answer), FirstResult::Elsewhere);
}

#[test]
fn a_note_up_to_two_folders_below_the_answer_is_below_and_a_third_is_not() {
    let answer = &["file:///v/answer.md"];
    assert_eq!(first("file:///v/a/x.md", answer), FirstResult::Below);
    assert_eq!(first("file:///v/a/b/x.md", answer), FirstResult::Below);
    assert_eq!(
        first("file:///v/a/b/c/x.md", answer),
        FirstResult::Elsewhere
    );
}

#[test]
fn a_folders_overview_note_is_above_the_notes_beside_it() {
    for overview in ["README.md", "index.md", "_index.md", "Postgres.md"] {
        assert_eq!(
            first(
                &format!("file:///n/postgres/{overview}"),
                &["file:///n/postgres/pooler.md"]
            ),
            FirstResult::Above,
            "{overview}"
        );
        assert_eq!(
            first(
                "file:///n/postgres/pooler.md",
                &[&format!("file:///n/postgres/{overview}")]
            ),
            FirstResult::Below,
            "{overview}"
        );
    }
}

#[test]
fn the_closest_acceptable_document_decides_the_relation() {
    assert_eq!(
        first(
            "file:///n/db/x.md",
            &["file:///other/a.md", "file:///n/db/b.md"]
        ),
        FirstResult::SameFolder
    );
}

#[test]
fn a_transcript_is_a_transcript_wherever_it_is_stored() {
    assert_eq!(
        classify_first(
            "file:///n/session.jsonl",
            "transcript",
            &strings(&["file:///n/a.md"])
        ),
        FirstResult::Transcript
    );
    assert_eq!(
        classify_first(
            "claude-session://1",
            "transcript",
            &strings(&["claude-session://1"])
        ),
        FirstResult::Answer
    );
}

#[test]
fn the_answers_rank_counts_documents_and_agrees_with_recall() {
    let retrieved = strings(&["a", "a", "a", "a", "b", "c", "d", "e", "f"]);
    assert_eq!(answer_rank(&retrieved, &strings(&["b"])), Some(2));
    assert_eq!(answer_rank(&retrieved, &strings(&["f"])), Some(6));
    assert_eq!(answer_rank(&retrieved, &strings(&["z"])), None);
    for answer in ["a", "b", "c", "d", "e", "f", "z"] {
        let in_top_five = answer_rank(&retrieved, &strings(&[answer])).is_some_and(|r| r <= 5);
        let recall = recall_at_k_any(std::slice::from_ref(&retrieved), &[strings(&[answer])], 5);
        assert_eq!(recall == 1.0, in_top_five, "{answer}");
    }
}

#[test]
fn chance_weighs_documents_by_their_chunks_and_leaves_the_answer_out() {
    let documents = [
        document("file:///n/answer.md", "markdown", 100),
        document("file:///n/sibling.md", "markdown", 1),
        document("file:///far/book.pdf", "pdf", 2),
        document("claude-session://1", "transcript", 7),
    ];
    let answers = strings(&["file:///n/answer.md"]);
    let chance = |kind| chance_of(kind, None, &answers, &documents);
    assert!((chance(FirstResult::SameFolder) - 0.1).abs() < 1e-9);
    assert!((chance(FirstResult::Elsewhere) - 0.2).abs() < 1e-9);
    assert!((chance(FirstResult::Transcript) - 0.7).abs() < 1e-9);
    assert_eq!(chance(FirstResult::Answer), 0.0);
}

#[test]
fn chance_over_an_index_holding_only_the_answer_is_zero() {
    let documents = [document("file:///n/answer.md", "markdown", 3)];
    let chance = chance_of(
        FirstResult::Elsewhere,
        None,
        &strings(&["file:///n/answer.md"]),
        &documents,
    );
    assert_eq!(chance, 0.0);
}

#[test]
fn the_table_separates_a_wrong_first_result_from_a_lost_answer() {
    let rows = [
        row("right", FirstResult::Answer, Some(1)),
        row("second", FirstResult::SameFolder, Some(2)),
        row("sixth", FirstResult::SameFolder, Some(6)),
        row("gone", FirstResult::Elsewhere, None),
        row("empty", FirstResult::Nothing, None),
    ];
    let expected = vec![strings(&["file:///n/answer.md"]); 5];
    let documents = [
        document("file:///n/answer.md", "markdown", 5),
        document("file:///n/sibling.md", "markdown", 1),
        document("file:///far/a.md", "markdown", 2),
    ];
    let table = render_first_results(&rows, &expected, &documents);
    let cells = |label: &str| -> Vec<String> {
        table
            .lines()
            .find(|l| l.trim_start().starts_with(label))
            .unwrap_or_else(|| panic!("no `{label}` row in\n{table}"))
            .trim_start()
            .trim_start_matches(label)
            .split_whitespace()
            .map(String::from)
            .collect()
    };
    assert!(table.contains("1 of 5 questions"), "{table}");
    assert_eq!(cells("same folder"), ["2", "1", "1.0"]);
    assert_eq!(cells("elsewhere, markdown"), ["1", "1", "2.0"]);
    assert_eq!(cells("nothing returned"), ["1", "1", "-"]);
    assert_eq!(cells("total"), ["4", "3"]);
    assert!(!table.contains("saved memory"), "{table}");
}

#[test]
fn results_from_elsewhere_are_split_by_what_kind_of_document_they_are() {
    let pdf = |query: &str| FirstResultRow {
        source_type: Some("pdf".into()),
        ..row(query, FirstResult::Elsewhere, Some(2))
    };
    let rows = [
        pdf("one"),
        pdf("two"),
        row("three", FirstResult::Elsewhere, None),
        row("four", FirstResult::SameFolder, None),
    ];
    let expected = vec![strings(&["file:///n/answer.md"]); 4];
    let documents = [
        document("file:///far/book.pdf", "pdf", 3),
        document("file:///far/note.md", "markdown", 1),
    ];
    let table = render_first_results(&rows, &expected, &documents);
    let line = |label: &str| {
        let found = table.lines().find(|l| l.contains(label));
        found
            .unwrap_or_else(|| panic!("no `{label}` row in\n{table}"))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(line("elsewhere, pdf"), "elsewhere, pdf 2 0 3.0");
    assert_eq!(line("elsewhere, markdown"), "elsewhere, markdown 1 1 1.0");
}

#[test]
fn a_run_with_no_wrong_first_result_prints_no_table() {
    let rows = [row("right", FirstResult::Answer, Some(1))];
    let table = render_first_results(&rows, &[strings(&["a"])], &[]);
    assert!(table.contains("1 of 1 questions"), "{table}");
    assert!(!table.contains("by chance"), "{table}");
}
