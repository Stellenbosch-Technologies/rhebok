use crate::common;

use assert_cmd::Command;
use rhebok::contexts::corpus::enrich::Enricher;
use rhebok::contexts::corpus::Indexer;
use rhebok::contexts::embedding::Embedder;
use rhebok::shared::domain::config::{Config, EmbedConfig};
use rhebok::shared::domain::model::{Chunk, Document, SourceType};
use rhebok::shared::infrastructure::store::IndexWriter;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const SUMMARY: &str = "This document is a textbook about operating systems.";
const PROBE: &str = "Reply with OK.";

struct Generate {
    url: String,
    prompts: Arc<Mutex<Vec<String>>>,
}

impl Generate {
    fn calls(&self) -> usize {
        self.prompts.lock().unwrap().len()
    }
}

fn generate_answering(response: &'static str) -> Generate {
    generate_by(move |_| response.to_string())
}

fn generate_by(answer: impl Fn(&str) -> String + Send + 'static) -> Generate {
    generate_with("stop", answer)
}

fn generate_cut_off(response: &'static str) -> Generate {
    generate_with("length", move |_| response.to_string())
}

fn generate_with(
    done_reason: &'static str,
    answer: impl Fn(&str) -> String + Send + 'static,
) -> Generate {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let prompts = Arc::new(Mutex::new(Vec::new()));
    let seen = prompts.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let (_, body) = read_request(&mut stream);
            let prompt = body["prompt"].as_str().unwrap_or_default().to_string();
            let reply =
                serde_json::json!({ "response": answer(&prompt), "done_reason": done_reason })
                    .to_string();
            seen.lock().unwrap().push(prompt);
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                )
                .as_bytes(),
            );
        }
    });
    Generate { url, prompts }
}

fn summarizing(url: &str) -> EmbedConfig {
    toml::from_str(&format!(
        "summarize_long_documents = true\nlong_document_chunks = 2\nchunk_tokens = 32\nollama_url = \"{url}\""
    ))
    .unwrap()
}

fn chunks_of(doc: &Document, n: i64) -> Vec<Chunk> {
    (0..n)
        .map(|ord| Chunk {
            id: Chunk::id(&doc.id, ord),
            doc_id: doc.id.clone(),
            ord,
            text: format!("page {ord} of the book"),
            embed_text: format!("{} > Chapter {ord}\n\npage {ord} of the book", doc.title),
            heading_path: format!("Chapter {ord}"),
            page_no: Some(ord + 1),
        })
        .collect()
}

fn book() -> Document {
    Document::new(
        SourceType::Pdf,
        "file:///books/os.pdf",
        "Modern Operating Systems",
        "Modern Operating Systems\n\nContents\n\n1 Introduction",
    )
}

fn handbook_text(parts: usize) -> String {
    let mut text = String::from("# Handbook\n\n");
    for i in 1..=parts {
        text.push_str(&format!(
            "## Part {i}\n\nPart {i} covers topic {i} of the handbook in a few plain words.\n\n"
        ));
    }
    text
}

fn handbook() -> Document {
    Document::new(
        SourceType::Markdown,
        "file:///notes/handbook.md",
        "Handbook",
        &handbook_text(8),
    )
}

fn note() -> Document {
    Document::new(
        SourceType::Markdown,
        "file:///notes/n.md",
        "Note",
        "# Note\n\nWe use Nix.",
    )
}

#[test]
fn summaries_are_off_by_default_and_start_past_twenty_chunks() {
    let cfg: EmbedConfig = toml::from_str("").unwrap();
    assert!(!cfg.summarize_long_documents);
    assert_eq!(cfg.long_document_chunks, 20);
    assert!(!Config::default().embed.summarize_long_documents);
    assert_eq!(Config::default().embed.long_document_chunks, 20);
}

#[test]
fn a_long_file_gets_one_summary_in_front_of_every_chunk() {
    let ollama = generate_answering(SUMMARY);
    let doc = book();
    let mut chunks = chunks_of(&doc, 3);
    let before = chunks.clone();

    Enricher::new(&summarizing(&ollama.url))
        .enrich(&doc, &mut chunks)
        .unwrap();

    assert_eq!(ollama.calls(), 1, "one call per document, not per chunk");
    for (after, before) in chunks.iter().zip(&before) {
        assert_eq!(
            after.embed_text,
            format!("{SUMMARY}\n\n{}", before.embed_text)
        );
        assert_eq!(after.text, before.text, "the displayed text never changes");
    }
}

#[test]
fn a_file_is_summarized_only_once_it_has_more_chunks_than_the_threshold() {
    let ollama = generate_answering(SUMMARY);
    let cfg: EmbedConfig = toml::from_str(&format!(
        "summarize_long_documents = true\nollama_url = \"{}\"",
        ollama.url
    ))
    .unwrap();
    let enricher = Enricher::new(&cfg);
    let doc = book();

    let mut at_threshold = chunks_of(&doc, 20);
    let before = at_threshold.clone();
    enricher.enrich(&doc, &mut at_threshold).unwrap();
    assert_eq!(ollama.calls(), 0);
    assert_eq!(at_threshold[0].embed_text, before[0].embed_text);

    let mut past_it = chunks_of(&doc, 21);
    enricher.enrich(&doc, &mut past_it).unwrap();
    assert_eq!(ollama.calls(), 1);
    assert!(past_it[0].embed_text.starts_with(SUMMARY));
}

#[test]
fn every_long_file_is_summarized_except_sessions_and_memories() {
    let ollama = generate_answering(SUMMARY);
    let enricher = Enricher::new(&summarizing(&ollama.url));
    for (source, summarized) in [
        (SourceType::Pdf, true),
        (SourceType::Markdown, true),
        (SourceType::Web, true),
        (SourceType::Transcript, false),
        (SourceType::Memory, false),
    ] {
        let doc = Document::new(source, "file:///n.md", "Note", "body");
        let mut chunks = chunks_of(&doc, 10);
        enricher.enrich(&doc, &mut chunks).unwrap();
        assert_eq!(
            chunks[0].embed_text.starts_with(SUMMARY),
            summarized,
            "{source:?}"
        );
    }
    assert_eq!(ollama.calls(), 3);
}

#[test]
fn the_summary_prompt_carries_the_title_and_only_the_opening_of_the_file() {
    let ollama = generate_answering(SUMMARY);
    let mut doc = book();
    doc.text = format!("OPENING {} TAIL-MARKER", "x".repeat(10_000));
    let mut chunks = chunks_of(&doc, 3);

    Enricher::new(&summarizing(&ollama.url))
        .enrich(&doc, &mut chunks)
        .unwrap();

    let prompts = ollama.prompts.lock().unwrap();
    assert!(prompts[0].contains("Modern Operating Systems"));
    assert!(prompts[0].contains("OPENING"));
    assert!(
        !prompts[0].contains("TAIL-MARKER"),
        "a 900-page textbook must not be sent whole"
    );
}

#[test]
fn an_empty_answer_leaves_the_chunks_as_they_were() {
    let ollama = generate_answering("   ");
    let doc = book();
    let mut chunks = chunks_of(&doc, 3);
    let before = chunks.clone();

    Enricher::new(&summarizing(&ollama.url))
        .enrich(&doc, &mut chunks)
        .unwrap();

    assert_eq!(chunks[0].embed_text, before[0].embed_text);
    assert_eq!(chunks[2].embed_text, before[2].embed_text);
}

#[test]
fn a_summary_cut_off_at_the_length_limit_keeps_only_its_whole_sentences() {
    let ollama = generate_cut_off("This is a manual for Oracle. It covers the install ste");
    let doc = book();
    let mut chunks = chunks_of(&doc, 3);
    let before = chunks.clone();

    Enricher::new(&summarizing(&ollama.url))
        .enrich(&doc, &mut chunks)
        .unwrap();

    assert_eq!(
        chunks[0].embed_text,
        format!("This is a manual for Oracle.\n\n{}", before[0].embed_text)
    );
}

#[test]
fn a_cut_off_summary_with_no_whole_sentence_is_left_out() {
    let ollama = generate_cut_off("This is a manual for Oracle Database and it covers the inst");
    let doc = book();
    let mut chunks = chunks_of(&doc, 3);
    let before = chunks.clone();

    Enricher::new(&summarizing(&ollama.url))
        .enrich(&doc, &mut chunks)
        .unwrap();

    assert_eq!(chunks[0].embed_text, before[0].embed_text);
}

#[test]
fn a_finished_summary_is_kept_whole_even_without_a_full_stop() {
    let ollama = generate_answering("A manual for Oracle Database 12c on Linux");
    let doc = book();
    let mut chunks = chunks_of(&doc, 3);

    Enricher::new(&summarizing(&ollama.url))
        .enrich(&doc, &mut chunks)
        .unwrap();

    assert!(chunks[0]
        .embed_text
        .starts_with("A manual for Oracle Database 12c on Linux\n\n"));
}

#[test]
fn an_unreachable_model_leaves_the_file_indexable() {
    let doc = book();
    let mut chunks = chunks_of(&doc, 3);
    let before = chunks.clone();
    let enricher = Enricher::new(&summarizing("http://127.0.0.1:1"));

    enricher
        .enrich(&doc, &mut chunks)
        .expect("a missing summary costs quality, never the index run");

    assert_eq!(chunks[0].embed_text, before[0].embed_text);
    assert!(enricher.summaries_failed());
}

#[test]
fn a_paused_enricher_asks_for_nothing_and_reports_no_failure() {
    let ollama = generate_answering(SUMMARY);
    let enricher = Enricher::new(&summarizing(&ollama.url));
    enricher.pause_summaries();
    let doc = book();
    let mut chunks = chunks_of(&doc, 3);

    let enriched = enricher.enrich(&doc, &mut chunks).unwrap();

    assert_eq!(ollama.calls(), 0);
    assert!(!enriched.summarized);
    assert!(!enricher.summaries_failed());
}

#[test]
fn summaries_and_contextual_blurbs_together_put_the_summary_first() {
    let ollama = generate_by(|prompt| {
        if prompt.contains("so a chunk taken from anywhere in it can be found") {
            "SUMMARY".to_string()
        } else {
            "BLURB".to_string()
        }
    });
    let cfg: EmbedConfig = toml::from_str(&format!(
        "summarize_long_documents = true\nlong_document_chunks = 2\ncontextual = true\nollama_url = \"{}\"",
        ollama.url
    ))
    .unwrap();
    let doc = book();
    let mut chunks = chunks_of(&doc, 3);
    let before = chunks.clone();

    Enricher::new(&cfg).enrich(&doc, &mut chunks).unwrap();

    assert_eq!(ollama.calls(), 4, "one summary and one blurb per chunk");
    for (after, before) in chunks.iter().zip(&before) {
        assert_eq!(
            after.embed_text,
            format!("SUMMARY\n\nBLURB\n\n{}", before.embed_text)
        );
    }
}

struct Recording(Arc<Mutex<Vec<String>>>);

impl Embedder for Recording {
    fn embed_documents(&self, texts: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
        self.0.lock().unwrap().extend(texts.iter().cloned());
        Ok(texts.iter().map(|t| common::hash_vec(t)).collect())
    }
    fn embed_query(&self, t: &str) -> anyhow::Result<Vec<f32>> {
        Ok(common::hash_vec(t))
    }
    fn warm(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn model_id(&self) -> String {
        "recording@4".into()
    }
    fn dimensions(&self) -> usize {
        4
    }
}

fn summarizing_indexer(dir: &std::path::Path, url: &str) -> (Indexer, Arc<Mutex<Vec<String>>>) {
    indexer_with(dir, summarizing(url))
}

fn indexer_with(dir: &std::path::Path, embed: EmbedConfig) -> (Indexer, Arc<Mutex<Vec<String>>>) {
    let embedded = Arc::new(Mutex::new(Vec::new()));
    let cfg = Config {
        embed,
        ..Default::default()
    };
    let idx = Indexer::new(
        IndexWriter::open(&dir.join("db"), 4).unwrap(),
        Box::new(Recording(embedded.clone())),
        cfg,
    )
    .silent();
    (idx, embedded)
}

#[test]
fn indexing_embeds_a_long_file_with_its_summary_and_a_short_one_without() {
    let ollama = generate_answering(SUMMARY);
    let dir = tempfile::tempdir().unwrap();
    let (idx, embedded) = summarizing_indexer(dir.path(), &ollama.url);

    idx.index_documents(&[handbook(), note()]).unwrap();

    let embedded = embedded.lock().unwrap();
    let long: Vec<&String> = embedded
        .iter()
        .filter(|t| t.contains("of the handbook"))
        .collect();
    assert!(long.len() > 2, "{long:?}");
    assert!(long.iter().all(|t| t.starts_with(SUMMARY)), "{long:?}");
    assert!(embedded
        .iter()
        .filter(|t| t.contains("We use Nix"))
        .all(|t| !t.contains(SUMMARY)));
    assert_eq!(ollama.calls(), 1);
}

#[test]
fn an_unchanged_long_file_is_not_summarized_again() {
    let ollama = generate_answering(SUMMARY);
    let dir = tempfile::tempdir().unwrap();
    let (idx, _) = summarizing_indexer(dir.path(), &ollama.url);

    idx.index_documents(&[handbook()]).unwrap();
    idx.index_documents(&[handbook()]).unwrap();

    assert_eq!(ollama.calls(), 1);
}

#[test]
fn a_file_the_model_had_nothing_to_say_about_is_not_asked_again() {
    let ollama = generate_answering("   ");
    let dir = tempfile::tempdir().unwrap();
    let (idx, _) = summarizing_indexer(dir.path(), &ollama.url);

    idx.index_documents(&[handbook()]).unwrap();
    idx.index_documents(&[handbook()]).unwrap();

    assert_eq!(ollama.calls(), 1);
}

#[test]
fn a_file_with_no_text_is_not_read_again_on_every_index() {
    let ollama = generate_answering(SUMMARY);
    let dir = tempfile::tempdir().unwrap();
    let (idx, _) = summarizing_indexer(dir.path(), &ollama.url);
    let mut blank = handbook();
    blank.text = String::new();
    blank.content_hash = Document::content_hash(&blank.text);

    idx.index_documents(std::slice::from_ref(&blank)).unwrap();
    let again = idx.index_documents(std::slice::from_ref(&blank)).unwrap();

    assert_eq!(again.skipped, 1);
    assert_eq!(again.updated, 0);
}

#[test]
fn a_long_session_is_never_read_again_for_a_summary_it_cannot_have() {
    let ollama = generate_answering(SUMMARY);
    let dir = tempfile::tempdir().unwrap();
    let (idx, embedded) = summarizing_indexer(dir.path(), &ollama.url);
    let session = Document::new(
        SourceType::Transcript,
        "claude-session:///sessions/long.jsonl",
        "A long session",
        &handbook_text(8),
    );

    let first = idx.index_documents(std::slice::from_ref(&session)).unwrap();
    assert!(first.chunks > 2, "the session is long: {}", first.chunks);
    let after_first = embedded.lock().unwrap().len();
    let again = idx.index_documents(std::slice::from_ref(&session)).unwrap();

    assert_eq!(again.skipped, 1);
    assert_eq!(embedded.lock().unwrap().len(), after_first);
    assert_eq!(ollama.calls(), 0);
}

#[test]
fn lowering_the_threshold_summarizes_a_file_already_indexed() {
    let ollama = generate_answering(SUMMARY);
    let dir = tempfile::tempdir().unwrap();
    let mut high = summarizing(&ollama.url);
    high.long_document_chunks = 50;
    {
        let (idx, _) = indexer_with(dir.path(), high);
        idx.index_documents(&[handbook()]).unwrap();
    }
    assert_eq!(ollama.calls(), 0);

    let (idx, embedded) = summarizing_indexer(dir.path(), &ollama.url);
    let stats = idx.index_documents(&[handbook()]).unwrap();

    assert_eq!(stats.updated, 1);
    assert_eq!(ollama.calls(), 1);
    assert!(embedded
        .lock()
        .unwrap()
        .iter()
        .all(|t| t.starts_with(SUMMARY)));
}

#[test]
fn a_paused_indexer_leaves_a_file_that_waits_for_its_summary_alone() {
    let ollama = generate_answering(SUMMARY);
    let dir = tempfile::tempdir().unwrap();
    {
        let (idx, _) = summarizing_indexer(dir.path(), "http://127.0.0.1:1");
        idx.index_documents(&[handbook()]).unwrap();
    }

    let (idx, embedded) = summarizing_indexer(dir.path(), &ollama.url);
    let stats = idx
        .pausing_summaries(true)
        .index_documents(&[handbook()])
        .unwrap();

    assert_eq!(stats.skipped, 1);
    assert!(embedded.lock().unwrap().is_empty());
    assert_eq!(ollama.calls(), 0);
}

#[test]
fn the_chat_model_is_required_when_long_files_are_summarized() {
    let mut cfg = Config::default();
    cfg.embed.summarize_long_documents = true;
    let models = rhebok::contexts::installation::ollama::ollama_models(&cfg);
    assert!(
        models.required.contains(&cfg.embed.enrich_model),
        "{:?}",
        models.required
    );
    assert_eq!(
        models
            .required
            .iter()
            .filter(|m| **m == cfg.embed.enrich_model)
            .count(),
        1
    );

    cfg.embed.contextual = true;
    let both = rhebok::contexts::installation::ollama::ollama_models(&cfg);
    assert_eq!(
        both.required
            .iter()
            .filter(|m| **m == cfg.embed.enrich_model)
            .count(),
        1,
        "listed once even when both features want it"
    );
}

fn text_vector(text: &str) -> Vec<f32> {
    let mut state = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    });
    (0..64)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % 2001) as f32 / 1000.0 - 1.0
        })
        .collect()
}

#[derive(Clone, Default)]
struct Fake {
    url: String,
    summaries_asked: Arc<AtomicUsize>,
    probes: Arc<AtomicUsize>,
    failures_left: Arc<Mutex<usize>>,
    broken: Arc<AtomicBool>,
    model_missing: Arc<AtomicBool>,
    delay_ms: Arc<AtomicUsize>,
    in_flight: Arc<AtomicUsize>,
    most_in_flight: Arc<AtomicUsize>,
    embedded: Arc<Mutex<Vec<String>>>,
}

impl Fake {
    fn start() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let fake = Fake {
            url: format!("http://{}", listener.local_addr().unwrap()),
            ..Default::default()
        };
        let state = fake.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let state = state.clone();
                std::thread::spawn(move || {
                    let (head, body) = read_request(&mut stream);
                    let (status, reply) = state.answer(&head, &body);
                    let reply = reply.to_string();
                    let _ = stream.write_all(
                        format!(
                            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                            reply.len()
                        )
                        .as_bytes(),
                    );
                });
            }
        });
        fake
    }

    fn answer(&self, head: &str, body: &serde_json::Value) -> (&'static str, serde_json::Value) {
        let not_found = (
            "404 Not Found",
            serde_json::json!({ "error": "model not found" }),
        );
        let boom = (
            "500 Internal Server Error",
            serde_json::json!({ "error": "model runner has unexpectedly stopped" }),
        );
        if head.starts_with("GET /v1/models") {
            return (
                "200 OK",
                serde_json::json!({ "data": [{ "id": "remote-model" }] }),
            );
        }
        if head.starts_with("POST /v1/embeddings") {
            let inputs: Vec<String> = body["input"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| t.as_str().map(str::to_string))
                .collect();
            self.embedded.lock().unwrap().extend(inputs.iter().cloned());
            let data: Vec<serde_json::Value> = inputs
                .iter()
                .enumerate()
                .map(|(i, t)| serde_json::json!({ "index": i, "embedding": text_vector(t) }))
                .collect();
            return ("200 OK", serde_json::json!({ "data": data }));
        }
        if !head.starts_with("POST /api/generate") {
            return not_found;
        }
        let probe = body["prompt"] == PROBE;
        if probe {
            self.probes.fetch_add(1, Ordering::SeqCst);
        } else {
            self.summaries_asked.fetch_add(1, Ordering::SeqCst);
            let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.most_in_flight.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(
                self.delay_ms.load(Ordering::SeqCst) as u64,
            ));
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
        }
        if self.model_missing.load(Ordering::SeqCst) {
            return not_found;
        }
        if self.broken.load(Ordering::SeqCst) {
            return boom;
        }
        if probe {
            return (
                "200 OK",
                serde_json::json!({ "response": "OK", "done_reason": "length" }),
            );
        }
        let failing = {
            let mut left = self.failures_left.lock().unwrap();
            let failing = *left > 0;
            if failing {
                *left -= 1;
            }
            failing
        };
        if failing {
            return boom;
        }
        (
            "200 OK",
            serde_json::json!({ "response": SUMMARY, "done_reason": "stop" }),
        )
    }

    fn asked(&self) -> usize {
        self.summaries_asked.load(Ordering::SeqCst)
    }

    fn probed(&self) -> usize {
        self.probes.load(Ordering::SeqCst)
    }

    fn embedded_since(&self, from: usize) -> Vec<String> {
        self.embedded.lock().unwrap()[from..].to_vec()
    }

    fn embedded_count(&self) -> usize {
        self.embedded.lock().unwrap().len()
    }
}

fn read_request(stream: &mut std::net::TcpStream) -> (String, serde_json::Value) {
    let mut received = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return (String::new(), serde_json::Value::Null),
            Ok(n) => received.extend_from_slice(&buf[..n]),
        }
        let Some(end) = received.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&received[..end]).to_string();
        let want: usize = head
            .to_ascii_lowercase()
            .lines()
            .find_map(|l| l.strip_prefix("content-length:").map(str::to_string))
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        if received.len() - (end + 4) >= want {
            let body = serde_json::from_slice(&received[end + 4..]).unwrap_or_default();
            return (head, body);
        }
    }
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/corpus/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

struct Sandbox {
    dir: tempfile::TempDir,
    fake: Fake,
    concurrency: usize,
}

struct Run {
    stdout: String,
    stderr: String,
}

impl Sandbox {
    fn with(files: &[(&str, Vec<u8>)]) -> Self {
        Self::with_workers(files, 4)
    }

    fn with_workers(files: &[(&str, Vec<u8>)], concurrency: usize) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let corpus = dir.path().join("corpus");
        std::fs::create_dir_all(&corpus).unwrap();
        for (name, bytes) in files {
            std::fs::write(corpus.join(name), bytes).unwrap();
        }
        let sandbox = Self {
            dir,
            fake: Fake::start(),
            concurrency,
        };
        sandbox.summaries(false);
        sandbox
    }

    fn long_and_short() -> Self {
        Self::with(&[
            ("a-handbook.md", handbook_text(8).into_bytes()),
            ("m-paper.pdf", fixture("paper.pdf")),
            ("z-note.md", b"# Build\n\nNix builds our code.".to_vec()),
        ])
    }

    fn summaries(&self, on: bool) {
        std::fs::write(
            self.dir.path().join("config.toml"),
            format!(
                "index_transcripts = false\nsources = [\"{}\"]\n\n[embed]\ndimensions = 64\n\
                 chunk_tokens = 32\nconcurrency = {}\nlong_document_chunks = 2\n\
                 summarize_long_documents = {on}\nollama_url = \"{}\"\n",
                self.dir.path().join("corpus").display(),
                self.concurrency,
                self.fake.url
            ),
        )
        .unwrap();
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.dir.path().join("corpus").join(name), text).unwrap();
    }

    fn run_in(&self, db: &std::path::Path, args: &[&str]) -> Run {
        let out = Command::cargo_bin("rhebok")
            .unwrap()
            .env("RHEBOK_DB", db)
            .env("RHEBOK_CONFIG", self.dir.path().join("config.toml"))
            .env("RHEBOK_EMBED_URL", &self.fake.url)
            .env("RHEBOK_EMBED_MODEL", "remote-model")
            .env_remove("RHEBOK_EMBED_TOKEN")
            .args(args)
            .output()
            .unwrap();
        let run = Run {
            stdout: String::from_utf8_lossy(&out.stdout).to_string(),
            stderr: String::from_utf8_lossy(&out.stderr).to_string(),
        };
        if args.first() == Some(&"index") {
            assert!(out.status.success(), "{}", run.stderr);
        }
        run
    }

    fn db(&self) -> std::path::PathBuf {
        self.dir.path().join("db")
    }

    fn run(&self, args: &[&str]) -> Run {
        self.run_in(&self.db(), args)
    }

    fn index(&self) -> Run {
        self.run(&["index"])
    }

    fn failure_mark(&self) -> std::path::PathBuf {
        rhebok::contexts::corpus::summary_retry_path(&self.db())
    }

    fn a_day_passes(&self) {
        let failed_at: u64 = std::fs::read_to_string(self.failure_mark())
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        std::fs::write(self.failure_mark(), (failed_at - 25 * 60 * 60).to_string()).unwrap();
    }

    fn agreement(&self) -> String {
        let doctor = self.run(&["doctor"]).stdout;
        doctor
            .lines()
            .find(|l| l.contains("agreement:"))
            .unwrap_or_else(|| panic!("no agreement line in:\n{doctor}"))
            .to_string()
    }
}

fn summarized(texts: &[String]) -> usize {
    texts.iter().filter(|t| t.contains(SUMMARY)).count()
}

#[test]
fn switching_summaries_on_or_off_applies_at_the_next_index_without_a_reindex() {
    let s = Sandbox::long_and_short();
    s.index();
    assert_eq!(s.fake.asked(), 0);

    s.summaries(true);
    let mark = s.fake.embedded_count();
    s.index();
    assert_eq!(s.fake.asked(), 1, "only the long file is summarized");
    assert!(summarized(&s.fake.embedded_since(mark)) > 0);

    s.index();
    assert_eq!(s.fake.asked(), 1, "an unchanged file is summarized once");

    s.summaries(false);
    let mark = s.fake.embedded_count();
    s.index();
    let after = s.fake.embedded_since(mark);
    assert!(
        !after.is_empty(),
        "the long file is embedded again without it"
    );
    assert_eq!(summarized(&after), 0);

    let mark = s.fake.embedded_count();
    s.index();
    assert!(s.fake.embedded_since(mark).is_empty());
}

#[test]
fn a_build_without_embeddings_gets_its_summaries_at_the_next_index() {
    let s = Sandbox::long_and_short();
    s.summaries(true);
    s.run(&["index", "--reindex", "--no-embed"]);
    s.run(&["index", "--backfill"]);
    assert_eq!(s.fake.asked(), 0);

    s.index();
    assert_eq!(s.fake.asked(), 1);
    s.index();
    assert_eq!(s.fake.asked(), 1);
}

#[test]
fn a_failed_summary_waits_a_day_before_it_is_tried_again() {
    let s = Sandbox::long_and_short();
    s.summaries(true);
    *s.fake.failures_left.lock().unwrap() = 1;

    let first = s.index();
    assert_eq!(s.fake.asked(), 1);
    assert!(
        first.stderr.contains("without a summary"),
        "{}",
        first.stderr
    );

    let mark = s.fake.embedded_count();
    let waiting = s.index();
    assert_eq!(s.fake.asked(), 1);
    assert_eq!(s.fake.probed(), 0);
    assert!(s.fake.embedded_since(mark).is_empty());
    assert!(
        waiting.stderr.contains("tries again in about"),
        "{}",
        waiting.stderr
    );

    s.a_day_passes();
    let mark = s.fake.embedded_count();
    s.index();
    assert_eq!(s.fake.asked(), 2);
    assert!(summarized(&s.fake.embedded_since(mark)) > 0);
    assert!(!s.failure_mark().exists(), "a summary made clears the wait");

    s.index();
    assert_eq!(s.fake.asked(), 2);
}

#[test]
fn a_model_that_fails_every_call_is_not_tried_on_every_index() {
    let s = Sandbox::long_and_short();
    s.summaries(true);
    s.fake.broken.store(true, Ordering::SeqCst);
    s.index();
    assert_eq!(s.fake.asked(), 1);

    let mark = s.fake.embedded_count();
    for _ in 0..3 {
        s.index();
    }
    assert_eq!(s.fake.asked(), 1);
    assert_eq!(s.fake.probed(), 0);
    assert!(
        s.fake.embedded_since(mark).is_empty(),
        "nothing is read again"
    );

    s.a_day_passes();
    s.index();
    assert_eq!(
        s.fake.probed(),
        1,
        "after a day one cheap call checks the model"
    );
    assert_eq!(s.fake.asked(), 1);
    assert!(s.fake.embedded_since(mark).is_empty());
    s.index();
    assert_eq!(s.fake.probed(), 1, "a failed check starts a new wait");

    s.fake.broken.store(false, Ordering::SeqCst);
    s.a_day_passes();
    s.index();
    assert_eq!(s.fake.probed(), 2);
    assert_eq!(s.fake.asked(), 2);
    assert!(summarized(&s.fake.embedded_since(mark)) > 0);
}

#[test]
fn a_run_with_an_ocr_pass_says_once_that_summaries_wait() {
    let s = Sandbox::with(&[("a-handbook.md", handbook_text(8).into_bytes())]);
    s.summaries(true);
    *s.fake.failures_left.lock().unwrap() = 1;
    s.index();

    std::fs::write(
        s.dir.path().join("corpus").join("scanned.pdf"),
        fixture("scanned.pdf"),
    )
    .unwrap();
    let waiting = s.index();
    assert!(
        waiting.stderr.contains("still need recognition"),
        "the run has an OCR pass: {}",
        waiting.stderr
    );
    assert_eq!(
        waiting.stderr.matches("tries again in about").count(),
        1,
        "{}",
        waiting.stderr
    );
}

#[test]
fn a_changed_file_is_indexed_without_asking_while_summaries_wait() {
    let s = Sandbox::long_and_short();
    s.summaries(true);
    *s.fake.failures_left.lock().unwrap() = 1;
    s.index();
    assert_eq!(s.fake.asked(), 1);

    s.write("a-handbook.md", &handbook_text(9));
    let mark = s.fake.embedded_count();
    let run = s.index();
    assert_eq!(s.fake.asked(), 1);
    let after = s.fake.embedded_since(mark);
    assert!(after.iter().any(|t| t.contains("Part 9")), "{after:?}");
    assert_eq!(summarized(&after), 0);
    assert!(run.stderr.contains("without a summary"), "{}", run.stderr);
}

#[test]
fn one_failure_stops_summaries_for_the_rest_of_the_run() {
    let files: Vec<(String, Vec<u8>)> = (0..6)
        .map(|i| (format!("book-{i}.md"), handbook_text(8 + i).into_bytes()))
        .collect();
    let files: Vec<(&str, Vec<u8>)> = files.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
    let s = Sandbox::with_workers(&files, 2);
    s.summaries(true);
    *s.fake.failures_left.lock().unwrap() = usize::MAX;
    s.index();
    let first = s.fake.asked();
    assert!(
        (1..=2).contains(&first),
        "at most the calls already in flight: {first}"
    );

    *s.fake.failures_left.lock().unwrap() = 0;
    s.a_day_passes();
    s.index();
    assert_eq!(
        s.fake.asked(),
        first + 6,
        "all six are tried again once the model answers"
    );
}

#[test]
fn summaries_are_asked_for_in_parallel() {
    let files: Vec<(String, Vec<u8>)> = (0..4)
        .map(|i| (format!("book-{i}.md"), handbook_text(8 + i).into_bytes()))
        .collect();
    let files: Vec<(&str, Vec<u8>)> = files.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
    let s = Sandbox::with_workers(&files, 4);
    s.summaries(true);
    s.fake.delay_ms.store(400, Ordering::SeqCst);
    s.index();
    assert_eq!(s.fake.asked(), 4);
    assert!(
        s.fake.most_in_flight.load(Ordering::SeqCst) > 1,
        "summary calls ran one at a time"
    );
}

#[test]
fn files_are_not_read_again_while_the_chat_model_is_missing() {
    let s = Sandbox::long_and_short();
    s.summaries(true);
    s.fake.model_missing.store(true, Ordering::SeqCst);
    s.index();
    let asked = s.fake.asked();

    let mark = s.fake.embedded_count();
    let again = s.index();
    assert_eq!(s.fake.asked(), asked);
    assert!(s.fake.embedded_since(mark).is_empty());
    assert!(
        again.stderr.contains("qwen3:4b-instruct"),
        "the run names the model: {}",
        again.stderr
    );
}

#[test]
fn a_restored_index_keeps_the_summaries_it_was_built_with() {
    let s = Sandbox::long_and_short();
    s.summaries(true);
    s.index();
    assert_eq!(s.fake.asked(), 1);

    let restored = s.dir.path().join("restored").join("db");
    std::fs::create_dir_all(restored.parent().unwrap()).unwrap();
    copy_dir(&s.db(), &restored);
    let mark = s.fake.embedded_count();
    s.run_in(&restored, &["index"]);
    assert_eq!(s.fake.asked(), 1);
    assert!(s.fake.embedded_since(mark).is_empty());
}

#[test]
fn a_restored_index_built_without_summaries_gets_them() {
    let s = Sandbox::long_and_short();
    s.index();

    let restored = s.dir.path().join("restored").join("db");
    std::fs::create_dir_all(restored.parent().unwrap()).unwrap();
    copy_dir(&s.db(), &restored);
    s.summaries(true);
    s.run_in(&restored, &["index"]);
    assert_eq!(s.fake.asked(), 1);
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn doctor_checks_agreement_on_a_row_without_a_summary() {
    let s = Sandbox::long_and_short();
    s.summaries(true);
    s.index();
    assert!(s.agreement().starts_with("ok"), "{}", s.agreement());
}

#[test]
fn doctor_trusts_the_index_not_the_config_after_the_setting_changes() {
    let s = Sandbox::long_and_short();
    s.summaries(true);
    s.index();
    s.summaries(false);
    let line = s.agreement();
    assert!(line.starts_with("ok"), "{line}");
}

#[test]
fn doctor_skips_agreement_when_every_row_carries_a_summary() {
    let s = Sandbox::with(&[("a-handbook.md", handbook_text(8).into_bytes())]);
    s.summaries(true);
    s.index();
    let line = s.agreement();
    assert!(line.starts_with("--"), "{line}");
    assert!(line.contains("summary"), "{line}");
    assert!(!line.contains("PDF"), "the only file is Markdown: {line}");
}
