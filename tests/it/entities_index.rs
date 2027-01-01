use crate::common::FakeEmbedder;
use rhebok::contexts::corpus::{IndexStats, Indexer};
use rhebok::shared::domain::config::Config;
use rhebok::shared::domain::entity_names::EXTRACTOR_KINDS;
use rhebok::shared::domain::model::{Document, SourceType};
use rhebok::shared::infrastructure::store::{IndexReader, IndexWriter};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const STAMP: &str = "entities_extractor";

fn config(enabled: bool) -> Config {
    let mut cfg = Config::default();
    cfg.entities.enabled = enabled;
    cfg
}

fn indexer(dir: &Path, enabled: bool) -> (Indexer, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let embedder = FakeEmbedder {
        calls: calls.clone(),
        queries: Arc::new(AtomicUsize::new(0)),
    };
    let store = IndexWriter::open(dir, 4).unwrap();
    (
        Indexer::new(store, Box::new(embedder), config(enabled)),
        calls,
    )
}

fn note(name: &str, text: &str) -> Document {
    Document::new(
        SourceType::Markdown,
        &format!("file:///notes/{name}.md"),
        name,
        text,
    )
}

fn sections(names: &[&str]) -> String {
    let filler = "pooling vectors retrieval embedding transcript fusion latency graph ".repeat(40);
    names
        .iter()
        .enumerate()
        .map(|(i, who)| format!("## Section {i}\n\n{who} reviewed this part.\n\n{filler}\n"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn extracted_mentions(idx: &Indexer) -> Vec<(String, String, String)> {
    let mut edges: Vec<_> = idx
        .store()
        .all_mentions_edges()
        .unwrap()
        .into_iter()
        .filter(|(_, _, kind)| EXTRACTOR_KINDS.contains(&kind.as_str()))
        .collect();
    edges.sort();
    edges
}

fn names(edges: &[(String, String, String)]) -> Vec<String> {
    edges.iter().map(|(_, name, _)| name.clone()).collect()
}

fn index(idx: &Indexer, docs: &[Document]) -> IndexStats {
    idx.index_documents(docs).unwrap()
}

#[test]
fn a_new_note_gets_its_mentions() {
    let dir = tempfile::tempdir().unwrap();
    let (idx, _) = indexer(dir.path(), true);
    let doc = note("review", "Graham Kendall reviewed the pooling design.");

    let stats = index(&idx, std::slice::from_ref(&doc));

    let edges = extracted_mentions(&idx);
    assert!(
        names(&edges).contains(&"Graham Kendall".to_string()),
        "{edges:?}"
    );
    assert_eq!(stats.chunks_extracted, 1);
    assert_eq!(
        idx.store().get_meta(STAMP).unwrap().as_deref(),
        Some("patterns/1")
    );
}

#[test]
fn reindexing_an_unchanged_corpus_extracts_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let docs = vec![
        note("a", "Graham Kendall reviewed the pooling design."),
        note("b", "Ticket ABC-123 was raised about example.com."),
    ];
    let before = {
        let (idx, _) = indexer(dir.path(), true);
        let first = index(&idx, &docs);
        assert_eq!(first.chunks_extracted, 2);
        extracted_mentions(&idx)
    };

    let (idx, _) = indexer(dir.path(), true);
    let second = index(&idx, &docs);

    assert_eq!(second.chunks_extracted, 0);
    assert_eq!(extracted_mentions(&idx), before);
}

#[test]
fn an_edited_note_extracts_only_the_chunks_that_changed() {
    let dir = tempfile::tempdir().unwrap();
    let original = note(
        "long",
        &sections(&["Alice Moreau", "Bruno Lindqvist", "Chandra Okafor"]),
    );
    {
        let (idx, _) = indexer(dir.path(), true);
        let first = index(&idx, std::slice::from_ref(&original));
        assert_eq!(first.chunks_extracted, first.chunks, "{first:?}");
    }

    let edited = note(
        "long",
        &sections(&["Alice Moreau", "Dmitri Volkov", "Chandra Okafor"]),
    );
    let (idx, _) = indexer(dir.path(), true);
    let second = index(&idx, std::slice::from_ref(&edited));

    assert!(second.chunks_reused > 0, "{second:?}");
    assert!(second.chunks_written > 0, "{second:?}");
    assert_eq!(second.chunks_extracted, second.chunks_written, "{second:?}");
    let found = names(&extracted_mentions(&idx));
    assert!(found.contains(&"Alice Moreau".to_string()), "{found:?}");
    assert!(found.contains(&"Dmitri Volkov".to_string()), "{found:?}");
    assert!(found.contains(&"Chandra Okafor".to_string()), "{found:?}");
    assert!(!found.contains(&"Bruno Lindqvist".to_string()), "{found:?}");
}

#[test]
fn changing_the_extractor_re_extracts_without_embedding() {
    let dir = tempfile::tempdir().unwrap();
    let mut tagged = note("a", "Graham Kendall reviewed the pooling design.");
    tagged.meta = serde_json::json!({ "project": "rhebok" });
    let docs = vec![
        tagged,
        note("b", "Ticket ABC-123 was raised about example.com."),
    ];
    let first_chunk = rhebok::shared::domain::model::Chunk::id(&docs[0].id, 0);
    let before = {
        let (idx, _) = indexer(dir.path(), true);
        index(&idx, &docs);
        idx.resolve_links(&docs).unwrap();
        idx.store().set_meta(STAMP, "patterns/0").unwrap();
        idx.store()
            .mention_entity(&first_chunk, "Ghost Writer", "person")
            .unwrap();
        extracted_mentions(&idx)
            .into_iter()
            .filter(|(_, name, _)| name != "Ghost Writer")
            .collect::<Vec<_>>()
    };

    let (idx, calls) = indexer(dir.path(), true);
    let stats = index(&idx, &docs);

    assert_eq!(calls.load(Ordering::SeqCst), 0, "nothing is re-embedded");
    assert_eq!(stats.chunks_extracted, 2, "{stats:?}");
    assert_eq!(extracted_mentions(&idx), before);
    assert_eq!(
        idx.store().get_meta(STAMP).unwrap().as_deref(),
        Some("patterns/1")
    );
    let project: Vec<_> = idx
        .store()
        .all_mentions_edges()
        .unwrap()
        .into_iter()
        .filter(|(_, _, kind)| kind == "project")
        .collect();
    assert_eq!(
        project,
        vec![(first_chunk, "rhebok".to_string(), "project".to_string())],
        "re-extraction must leave the project mentions resolve_links wrote"
    );
}

#[test]
fn toggling_entities_with_the_same_extractor_extracts_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let docs = vec![note("a", "Graham Kendall reviewed the pooling design.")];
    {
        let (idx, _) = indexer(dir.path(), true);
        index(&idx, &docs);
    }
    {
        let (idx, _) = indexer(dir.path(), false);
        index(&idx, &docs);
    }

    let (idx, _) = indexer(dir.path(), true);
    let stats = index(&idx, &docs);

    assert_eq!(stats.chunks_extracted, 0);
    assert!(names(&extracted_mentions(&idx)).contains(&"Graham Kendall".to_string()));
}

#[test]
fn a_note_added_while_entities_were_off_gets_its_mentions_when_they_come_back_on() {
    let dir = tempfile::tempdir().unwrap();
    let first = note("a", "Graham Kendall reviewed the pooling design.");
    let later = note("b", "Priya Raman wrote the rollout plan.");
    {
        let (idx, _) = indexer(dir.path(), true);
        index(&idx, std::slice::from_ref(&first));
    }
    {
        let (idx, _) = indexer(dir.path(), false);
        index(&idx, &[first.clone(), later.clone()]);
        assert_eq!(idx.store().get_meta(STAMP).unwrap(), None);
    }

    let (idx, calls) = indexer(dir.path(), true);
    let stats = index(&idx, &[first, later]);

    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(stats.chunks_extracted, 2);
    let found = names(&extracted_mentions(&idx));
    assert!(found.contains(&"Priya Raman".to_string()), "{found:?}");
    assert!(found.contains(&"Graham Kendall".to_string()), "{found:?}");
}

#[test]
fn transcripts_are_never_extracted() {
    let dir = tempfile::tempdir().unwrap();
    let (idx, _) = indexer(dir.path(), true);
    let session = Document::new(
        SourceType::Transcript,
        "claude-session:///sessions/one.jsonl",
        "one",
        "Graham Kendall reviewed the pooling design with ticket ABC-123.",
    );

    index(&idx, std::slice::from_ref(&session));

    assert_eq!(extracted_mentions(&idx), vec![]);
}

#[test]
fn entities_off_writes_no_mentions_and_no_stamp() {
    let dir = tempfile::tempdir().unwrap();
    let (idx, _) = indexer(dir.path(), false);

    let stats = index(
        &idx,
        &[note("a", "Graham Kendall reviewed the pooling design.")],
    );

    assert_eq!(stats.chunks_extracted, 0);
    assert_eq!(extracted_mentions(&idx), vec![]);
    assert_eq!(idx.store().get_meta(STAMP).unwrap(), None);
}

#[test]
fn clearing_extracted_mentions_keeps_every_other_kind() {
    let dir = tempfile::tempdir().unwrap();
    let (idx, _) = indexer(dir.path(), true);
    let doc = note("a", "Graham Kendall reviewed the pooling design.");
    index(&idx, std::slice::from_ref(&doc));
    let chunk = rhebok::shared::domain::model::Chunk::id(&doc.id, 0);
    idx.store()
        .mention_entity(&chunk, "rhebok", "project")
        .unwrap();
    idx.store()
        .mention_entity(&chunk, "notes/a.md", "file")
        .unwrap();
    let extracted = extracted_mentions(&idx).len();
    assert!(extracted > 0);

    let cleared = idx.store().clear_extracted_mentions().unwrap();

    assert_eq!(cleared, extracted);
    let mut left = idx.store().all_mentions_edges().unwrap();
    left.sort();
    assert_eq!(
        left,
        vec![
            (chunk.clone(), "notes/a.md".to_string(), "file".to_string()),
            (chunk, "rhebok".to_string(), "project".to_string()),
        ]
    );
}

#[test]
fn chunk_texts_for_extraction_lists_prose_chunks_and_never_transcripts_or_memories() {
    let dir = tempfile::tempdir().unwrap();
    let (idx, _) = indexer(dir.path(), false);
    let doc = note("a", "Graham Kendall reviewed the pooling design.");
    let clipping = Document::new(
        SourceType::Web,
        "https://example.com/pooling",
        "pooling",
        "Priya Raman wrote about pooling.",
    );
    let session = Document::new(
        SourceType::Transcript,
        "claude-session:///sessions/one.jsonl",
        "one",
        "a transcript line",
    );
    let memory = Document::new(
        SourceType::Memory,
        "memory://lesson/one",
        "one",
        "a remembered lesson",
    );
    index(&idx, &[doc.clone(), clipping.clone(), session, memory]);

    let mut rows = idx.store().chunk_texts_for_extraction().unwrap();
    rows.sort();

    let mut want = vec![
        (
            rhebok::shared::domain::model::Chunk::id(&doc.id, 0),
            "markdown".to_string(),
        ),
        (
            rhebok::shared::domain::model::Chunk::id(&clipping.id, 0),
            "web".to_string(),
        ),
    ];
    want.sort();
    let got: Vec<(String, String)> = rows
        .iter()
        .map(|(id, _, source)| (id.clone(), source.clone()))
        .collect();
    assert_eq!(got, want);
    assert!(rows
        .iter()
        .any(|(_, text, _)| text.contains("Graham Kendall")));
}

#[test]
fn an_indexer_writing_the_live_store_leaves_full_passes_to_the_index() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("db");
    let side_file = rhebok::contexts::corpus::extraction_stamp_path(&db);
    let first = note("a", "Graham Kendall reviewed the pooling design.");
    {
        let (idx, _) = indexer(&db, true);
        index(&idx, std::slice::from_ref(&first));
        idx.store().set_meta(STAMP, "patterns/0").unwrap();
        idx.store()
            .mention_entity(
                &rhebok::shared::domain::model::Chunk::id(&first.id, 0),
                "Ghost Writer",
                "person",
            )
            .unwrap();
    }
    std::fs::write(&side_file, "{}").unwrap();

    let added = note("b", "Priya Raman wrote the rollout plan.");
    {
        let (idx, _) = indexer(&db, true);
        let idx = idx.writing_the_live_store(db.clone());
        let stats = index(&idx, &[first.clone(), added.clone()]);

        assert_eq!(stats.chunks_extracted, 1, "only the added chunk: {stats:?}");
        assert_eq!(
            idx.store().get_meta(STAMP).unwrap().as_deref(),
            Some("patterns/0"),
            "the stamp is left for the index to settle"
        );
        let found = names(&extracted_mentions(&idx));
        assert!(found.contains(&"Ghost Writer".to_string()), "{found:?}");
        assert!(found.contains(&"Priya Raman".to_string()), "{found:?}");
    }
    assert!(side_file.exists(), "no stamp key changed");

    let (idx, _) = indexer(&db, false);
    let idx = idx.writing_the_live_store(db.clone());
    index(
        &idx,
        &[first, added, note("c", "Mei Tanaka checked the numbers.")],
    );
    assert_eq!(idx.store().get_meta(STAMP).unwrap(), None);
    assert!(
        !side_file.exists(),
        "a live write that changes a stamp key removes the fast path's copy"
    );
}

fn write_config(dir: &Path, notes: &Path, ollama: &str, entities: &str) -> std::path::PathBuf {
    let path = dir.join("config.toml");
    std::fs::write(
        &path,
        format!(
            "index_transcripts = false\nsources = [\"{}\"]\n\n[embed]\nollama_url = \"{ollama}\"\n\n[entities]\n{entities}\n",
            notes.display()
        ),
    )
    .unwrap();
    path
}

fn run_index(db: &Path, cfg: &Path) {
    assert_cmd::Command::cargo_bin("rhebok")
        .unwrap()
        .env("RHEBOK_DB", db)
        .env("RHEBOK_CONFIG", cfg)
        .arg("index")
        .assert()
        .success();
}

#[cfg(unix)]
fn generation(db: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(db).unwrap().ino()
}

fn live_mentions(db: &Path) -> Vec<String> {
    let store = IndexReader::open(db, 512).unwrap();
    let mut found: Vec<String> = store
        .all_mentions_edges()
        .unwrap()
        .into_iter()
        .map(|(_, name, _)| name)
        .collect();
    found.sort();
    found
}

#[cfg(unix)]
#[test]
fn turning_entities_on_over_an_unchanged_corpus_is_not_a_no_op() {
    let t = tempfile::tempdir().unwrap();
    let notes = t.path().join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(
        notes.join("review.md"),
        "# Review\n\nGraham Kendall reviewed the pooling design.",
    )
    .unwrap();
    let ollama = crate::common::fake_ollama();
    let db = t.path().join("db");

    let off = write_config(t.path(), &notes, &ollama, "enabled = false");
    run_index(&db, &off);
    assert!(!live_mentions(&db).contains(&"Graham Kendall".to_string()));
    let unchanged = generation(&db);
    run_index(&db, &off);
    assert_eq!(generation(&db), unchanged, "an unchanged corpus is a no-op");

    let on = write_config(t.path(), &notes, &ollama, "enabled = true");
    run_index(&db, &on);
    assert!(
        live_mentions(&db).contains(&"Graham Kendall".to_string()),
        "{:?}",
        live_mentions(&db)
    );

    let settled = generation(&db);
    run_index(&db, &on);
    assert_eq!(
        generation(&db),
        settled,
        "once the stamp matches, an unchanged corpus is a no-op again"
    );
}

#[cfg(unix)]
#[test]
fn rhebok_add_never_runs_the_full_extraction_pass() {
    let t = tempfile::tempdir().unwrap();
    let notes = t.path().join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(
        notes.join("review.md"),
        "# Review\n\nGraham Kendall reviewed the pooling design.",
    )
    .unwrap();
    let ollama = crate::common::fake_ollama();
    let db = t.path().join("db");
    let cfg = write_config(t.path(), &notes, &ollama, "enabled = true");
    run_index(&db, &cfg);
    {
        let store = IndexWriter::open(&db, 512).unwrap();
        store.set_meta(STAMP, "patterns/0").unwrap();
    }
    let extra = t.path().join("extra.md");
    std::fs::write(&extra, "# Plan\n\nPriya Raman wrote the rollout plan.").unwrap();

    assert_cmd::Command::cargo_bin("rhebok")
        .unwrap()
        .env("RHEBOK_DB", &db)
        .env("RHEBOK_CONFIG", &cfg)
        .arg("add")
        .arg(&extra)
        .assert()
        .success();

    let store = IndexReader::open(&db, 512).unwrap();
    assert_eq!(
        store.get_meta(STAMP).unwrap().as_deref(),
        Some("patterns/0"),
        "`rhebok add` leaves the full pass, and the stamp, to `rhebok index`"
    );
    let found: Vec<String> = store
        .all_mentions_edges()
        .unwrap()
        .into_iter()
        .map(|(_, name, _)| name)
        .collect();
    assert!(found.contains(&"Priya Raman".to_string()), "{found:?}");
}

#[test]
fn a_document_with_no_chunks_is_not_counted_as_eligible() {
    let dir = tempfile::tempdir().unwrap();
    let (idx, _) = indexer(dir.path(), true);
    let minimum = rhebok::shared::infrastructure::pack::graph::LINK_MIN_ELIGIBLE as i64;

    let docs: Vec<Document> = (0..minimum - 1)
        .map(|i| {
            note(
                &format!("note{i:02}"),
                &format!("Note number {i} about pooling."),
            )
        })
        .collect();
    index(&idx, &docs);
    idx.store()
        .upsert_document(&note("empty", "a document nothing was chunked from"))
        .unwrap();
    index(
        &idx,
        &[
            Document::new(
                SourceType::Transcript,
                "claude-session:///sessions/one.jsonl",
                "one",
                "a transcript line",
            ),
            Document::new(
                SourceType::Memory,
                "memory://lesson/one",
                "one",
                "a remembered lesson",
            ),
        ],
    );

    let ids = idx.store().eligible_document_ids().unwrap();
    assert_eq!(ids.len() as i64, minimum - 1);
    assert_eq!(
        idx.store().count_eligible_documents().unwrap(),
        ids.len() as i64
    );
    assert!(idx.store().count_eligible_documents().unwrap() < minimum);

    index(&idx, &[note("last", "The note that makes forty.")]);
    assert_eq!(idx.store().count_eligible_documents().unwrap(), minimum);
}

#[test]
fn a_compacted_copy_keeps_every_mention_once() {
    let src = tempfile::tempdir().unwrap();
    let docs = vec![
        note("a", "Graham Kendall reviewed the pooling design."),
        note(
            "b",
            "Graham Kendall raised ticket ABC-123 about example.com.",
        ),
    ];
    let before = {
        let (idx, _) = indexer(src.path(), true);
        index(&idx, &docs);
        extracted_mentions(&idx)
    };
    assert!(before.len() >= 3, "{before:?}");

    let snap = rhebok::contexts::corpus::read_source_for_test(&config(true), src.path()).unwrap();
    let dst = tempfile::tempdir().unwrap();
    let copy = IndexWriter::open(dst.path(), 4).unwrap();
    rhebok::contexts::corpus::copy_snapshot(&copy, &snap).unwrap();

    let mut after: Vec<_> = copy
        .all_mentions_edges()
        .unwrap()
        .into_iter()
        .filter(|(_, _, kind)| EXTRACTOR_KINDS.contains(&kind.as_str()))
        .collect();
    after.sort();
    assert_eq!(after, before);
}
