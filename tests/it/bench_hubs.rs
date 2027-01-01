use rhebok::contexts::evaluation::bench::{
    crowding_documents, hubness, indexed_documents, render_hubs, times_returned, CrowdingDocument,
    FirstResult, FirstResultRow, IndexedDocument, NEIGHBOURS,
};
use rhebok::shared::infrastructure::pack::records::Record;
use rhebok::shared::infrastructure::pack::scope::RowSet;
use rhebok::shared::infrastructure::pack::{Pack, PackBuilder};

const DIMS: usize = 64;
const RIM: usize = 40;

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn record(row: usize, doc: &str, source_type: &str) -> Record {
    Record {
        chunk_id: format!("{doc}:{row}"),
        doc_id: doc.into(),
        text: format!("chunk {row}"),
        heading_path: String::new(),
        uri: format!("file:///n/{doc}.md"),
        title: doc.into(),
        page_no: None,
        source_type: source_type.into(),
        inbound: 0,
        lifecycle: Default::default(),
        last_used: None,
        memory: None,
        memory_text: None,
        superseded_by: None,
    }
}

fn unit(mut v: Vec<f32>) -> Vec<f32> {
    let length = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.iter_mut().for_each(|x| *x /= length);
    v
}

fn spoke(i: usize) -> Vec<f32> {
    let mut v = vec![0.0; DIMS];
    v[i] = 1.0;
    v
}

fn wheel(dir: &std::path::Path) -> Pack {
    let centre = unit((0..DIMS).map(|i| if i < RIM { 1.0 } else { 0.0 }).collect());
    let mut rows: Vec<(Record, Vec<f32>)> = (0..RIM)
        .map(|i| (record(i, &format!("rim{i:02}"), "markdown"), spoke(i)))
        .collect();
    rows.push((record(RIM, "the-centre", "markdown"), centre));
    PackBuilder::new(dir, "fake@64", DIMS)
        .rows(rows)
        .build()
        .unwrap();
    Pack::open(dir, "fake@64", DIMS).unwrap()
}

#[test]
fn a_chunk_near_everything_is_returned_for_every_other_chunk() {
    let dir = tempfile::tempdir().unwrap();
    let found = times_returned(&wheel(dir.path()), None, 1_000)
        .unwrap()
        .unwrap();
    assert_eq!(found.asked, RIM + 1);
    assert_eq!(found.by_row[&RIM], RIM as u32);
}

#[test]
fn a_chunk_never_counts_as_its_own_neighbour() {
    let dir = tempfile::tempdir().unwrap();
    let found = times_returned(&wheel(dir.path()), None, 1_000)
        .unwrap()
        .unwrap();
    let total: u32 = found.by_row.values().sum();
    assert_eq!(total as usize, (RIM + 1) * NEIGHBOURS);
    assert!(found.by_row.values().all(|&n| n as usize <= RIM));
}

#[test]
fn a_sample_asks_fewer_chunks_but_still_counts_every_one() {
    let dir = tempfile::tempdir().unwrap();
    let found = times_returned(&wheel(dir.path()), None, 10)
        .unwrap()
        .unwrap();
    assert_eq!(found.asked, 10);
    assert_eq!(found.by_row.len(), RIM + 1);
    assert_eq!(found.by_row.values().sum::<u32>(), 100);
}

#[test]
fn a_chunk_left_out_of_the_bench_neither_asks_nor_answers() {
    let dir = tempfile::tempdir().unwrap();
    let pack = wheel(dir.path());
    let mut scope = RowSet::all(pack.rows());
    scope.remove(RIM);
    let found = times_returned(&pack, Some(&scope), 1_000).unwrap().unwrap();
    assert_eq!(found.asked, RIM);
    assert!(!found.by_row.contains_key(&RIM));
}

#[test]
fn an_index_too_small_to_have_strangers_is_not_measured() {
    let dir = tempfile::tempdir().unwrap();
    let pack = wheel(dir.path());
    let mut scope = RowSet::all(pack.rows());
    for row in NEIGHBOURS + 1..pack.rows() {
        scope.remove(row);
    }
    assert_eq!(times_returned(&pack, Some(&scope), 1_000).unwrap(), None);
}

#[test]
fn indexed_documents_count_only_the_chunks_in_scope() {
    let dir = tempfile::tempdir().unwrap();
    let rows = vec![
        (record(0, "a", "markdown"), spoke(0)),
        (record(1, "a", "markdown"), spoke(1)),
        (record(2, "a", "markdown"), spoke(2)),
        (record(3, "b", "transcript"), spoke(3)),
    ];
    PackBuilder::new(dir.path(), "fake@64", DIMS)
        .rows(rows)
        .build()
        .unwrap();
    let pack = Pack::open(dir.path(), "fake@64", DIMS).unwrap();
    let mut scope = RowSet::all(pack.rows());
    scope.remove(1);
    let documents = indexed_documents(&pack, Some(&scope)).unwrap();
    let found: Vec<(&str, &str, usize)> = documents
        .iter()
        .map(|d| (d.uri.as_str(), d.source_type.as_str(), d.chunks))
        .collect();
    assert_eq!(
        found,
        [
            ("file:///n/a.md", "markdown", 2),
            ("file:///n/b.md", "transcript", 1)
        ]
    );
}

#[test]
fn an_even_spread_has_no_skew_and_no_hubs() {
    let measured = hubness(&[10; 50], 50).unwrap();
    assert_eq!(measured.skewness, 0.0);
    assert_eq!(measured.never_returned, 0.0);
    assert_eq!(measured.hubs, 0);
}

#[test]
fn skewness_is_the_third_standardised_moment() {
    let measured = hubness(&[0, 0, 0, 4], 4).unwrap();
    assert!(
        (measured.skewness - 1.154_700_5).abs() < 1e-6,
        "{measured:?}"
    );
    assert_eq!(measured.never_returned, 0.75);
    assert_eq!(measured.most_returned, 4);
}

#[test]
fn a_hub_is_returned_more_than_two_deviations_above_the_mean() {
    let mut counts = vec![1; 99];
    counts.push(101);
    let measured = hubness(&counts, 20).unwrap();
    assert_eq!(measured.hub_from, 22);
    assert_eq!(measured.hubs, 1);
}

#[test]
fn chance_says_what_a_sample_this_small_would_leave_out_anyway() {
    let measured = hubness(&vec![1; 1_001], 100).unwrap();
    assert!(
        (measured.never_returned_by_chance - 0.99f64.powi(100)).abs() < 1e-9,
        "{measured:?}"
    );
    let chance_skew = (1.0 - 0.02) / (100.0f64 * 0.01 * 0.99).sqrt();
    assert!((measured.skewness_by_chance - chance_skew).abs() < 1e-9);
}

#[test]
fn nothing_asked_measures_nothing() {
    assert_eq!(hubness(&[], 0), None);
    assert_eq!(hubness(&[0, 0, 0], 0), None);
}

fn book(uri: &str, chunks: usize) -> IndexedDocument {
    IndexedDocument {
        uri: uri.into(),
        source_type: "pdf".into(),
        chunks,
    }
}

#[test]
fn a_document_crowds_a_question_once_and_never_the_one_it_answers() {
    let retrieved = vec![
        strings(&["hub", "hub", "a"]),
        strings(&["hub", "b"]),
        strings(&["x", "hub"]),
        strings(&["hub"]),
    ];
    let answers = vec![
        strings(&["a"]),
        strings(&["b"]),
        strings(&["c"]),
        strings(&["hub"]),
    ];
    assert_eq!(
        crowding_documents(&retrieved, &answers, 5, &[book("hub", 12)]),
        [CrowdingDocument {
            uri: "hub".into(),
            questions: 3,
            chunks: 12
        }]
    );
}

#[test]
fn only_the_first_k_documents_crowd_a_question() {
    let retrieved = vec![strings(&["a", "a", "b", "late"]); 3];
    let answers = vec![strings(&["z"]); 3];
    let uris: Vec<String> = crowding_documents(&retrieved, &answers, 2, &[])
        .into_iter()
        .map(|d| d.uri)
        .collect();
    assert_eq!(uris, ["a", "b"]);
}

#[test]
fn the_hub_section_compares_wrong_first_results_with_right_ones() {
    let first = |kind, hub| FirstResultRow {
        query: "q".into(),
        first: Some("file:///x.md".into()),
        source_type: Some("markdown".into()),
        kind,
        answer_rank: None,
        hub,
    };
    let rows = [
        first(FirstResult::Elsewhere, true),
        first(FirstResult::SameFolder, false),
        first(FirstResult::Answer, true),
        first(FirstResult::Answer, false),
        first(FirstResult::Answer, false),
        FirstResultRow {
            first: None,
            ..first(FirstResult::Nothing, false)
        },
    ];
    let crowding = [CrowdingDocument {
        uri: "file:///hub.md".into(),
        questions: 7,
        chunks: 1,
    }];
    let text = render_hubs(&hubness(&[0, 0, 0, 4], 4).unwrap(), &rows, &crowding, 30);
    assert!(text.contains("1 of 2 wrong"), "{text}");
    assert!(text.contains("1 of 3 right"), "{text}");
    let crowding_line: Vec<&str> = text
        .lines()
        .find(|l| l.contains("file:///hub.md"))
        .expect("the crowding document is listed")
        .split_whitespace()
        .collect();
    assert_eq!(crowding_line, ["7", "25.0%", "file:///hub.md"]);
    assert!(text.contains("30 questions"), "{text}");
}
