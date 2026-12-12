use crate::common;

use assert_cmd::Command;
use rhebok::config::{Config, EmbedConfig};
use rhebok::embed::Embedder;
use rhebok::enrich::Enricher;
use rhebok::index::Indexer;
use rhebok::model::{Chunk, Document, SourceType};
use rhebok::store::Store;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const SUMMARY: &str = "This document is a textbook about operating systems.";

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
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let prompts = Arc::new(Mutex::new(Vec::new()));
    let seen = prompts.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let (_, body) = read_request(&mut stream);
            let prompt = body["prompt"].as_str().unwrap_or_default().to_string();
            let reply = serde_json::json!({ "response": answer(&prompt), "done_reason": "stop" })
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
    toml::from_str(&format!("summarize_pdfs = true\nollama_url = \"{url}\"")).unwrap()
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

#[test]
fn summaries_are_off_by_default() {
    let cfg: EmbedConfig = toml::from_str("").unwrap();
    assert!(!cfg.summarize_pdfs);
    assert!(!Config::default().embed.summarize_pdfs);
}

#[test]
fn a_pdf_gets_one_summary_in_front_of_every_chunk() {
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
fn only_pdfs_are_summarized() {
    let ollama = generate_answering(SUMMARY);
    let enricher = Enricher::new(&summarizing(&ollama.url));
    for source in [
        SourceType::Markdown,
        SourceType::Web,
        SourceType::Transcript,
        SourceType::Memory,
    ] {
        let doc = Document::new(source, "file:///n.md", "Note", "body");
        let mut chunks = chunks_of(&doc, 2);
        let before = chunks.clone();
        enricher.enrich(&doc, &mut chunks).unwrap();
        assert_eq!(
            chunks.iter().map(|c| &c.embed_text).collect::<Vec<_>>(),
            before.iter().map(|c| &c.embed_text).collect::<Vec<_>>(),
            "{source:?} is not a PDF"
        );
    }
    assert_eq!(ollama.calls(), 0);
}

#[test]
fn the_summary_prompt_carries_the_title_and_only_the_opening_of_the_pdf() {
    let ollama = generate_answering(SUMMARY);
    let mut doc = book();
    doc.text = format!("OPENING {} TAIL-MARKER", "x".repeat(10_000));
    let mut chunks = chunks_of(&doc, 1);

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
    let mut chunks = chunks_of(&doc, 2);
    let before = chunks.clone();

    Enricher::new(&summarizing(&ollama.url))
        .enrich(&doc, &mut chunks)
        .unwrap();

    assert_eq!(chunks[0].embed_text, before[0].embed_text);
    assert_eq!(chunks[1].embed_text, before[1].embed_text);
}

#[test]
fn an_unreachable_model_leaves_the_pdf_indexable() {
    let doc = book();
    let mut chunks = chunks_of(&doc, 2);
    let before = chunks.clone();

    Enricher::new(&summarizing("http://127.0.0.1:1"))
        .enrich(&doc, &mut chunks)
        .expect("a missing summary costs quality, never the index run");

    assert_eq!(chunks[0].embed_text, before[0].embed_text);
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
        "summarize_pdfs = true\ncontextual = true\nollama_url = \"{}\"",
        ollama.url
    ))
    .unwrap();
    let doc = book();
    let mut chunks = chunks_of(&doc, 2);
    let before = chunks.clone();

    Enricher::new(&cfg).enrich(&doc, &mut chunks).unwrap();

    assert_eq!(ollama.calls(), 3, "one summary and one blurb per chunk");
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
    let embedded = Arc::new(Mutex::new(Vec::new()));
    let cfg = Config {
        embed: summarizing(url),
        ..Default::default()
    };
    let idx = Indexer::new(
        Store::open(&dir.join("db"), 4).unwrap(),
        Box::new(Recording(embedded.clone())),
        cfg,
    )
    .silent();
    (idx, embedded)
}

#[test]
fn indexing_embeds_a_pdf_with_its_summary_and_a_note_without() {
    let ollama = generate_answering(SUMMARY);
    let dir = tempfile::tempdir().unwrap();
    let (idx, embedded) = summarizing_indexer(dir.path(), &ollama.url);
    let mut pdf = book();
    pdf.text = "## Processes\n\nA process is a program in execution.".into();
    pdf.content_hash = Document::content_hash(&pdf.text);
    let note = Document::new(
        SourceType::Markdown,
        "file:///notes/n.md",
        "Note",
        "# Note\n\nWe use Nix.",
    );

    idx.index_documents(&[pdf, note]).unwrap();

    let embedded = embedded.lock().unwrap();
    let pdf_texts: Vec<&String> = embedded
        .iter()
        .filter(|t| t.contains("A process is a program"))
        .collect();
    assert!(!pdf_texts.is_empty());
    assert!(
        pdf_texts.iter().all(|t| t.starts_with(SUMMARY)),
        "{pdf_texts:?}"
    );
    assert!(embedded
        .iter()
        .filter(|t| t.contains("We use Nix"))
        .all(|t| !t.contains(SUMMARY)));
}

#[test]
fn an_unchanged_pdf_is_not_summarized_again() {
    let ollama = generate_answering(SUMMARY);
    let dir = tempfile::tempdir().unwrap();
    let (idx, _) = summarizing_indexer(dir.path(), &ollama.url);
    let pdf = book();

    idx.index_documents(std::slice::from_ref(&pdf)).unwrap();
    idx.index_documents(std::slice::from_ref(&pdf)).unwrap();

    assert_eq!(ollama.calls(), 1);
}

#[test]
fn a_pdf_the_model_had_nothing_to_say_about_is_not_asked_again() {
    let ollama = generate_answering("   ");
    let dir = tempfile::tempdir().unwrap();
    let (idx, _) = summarizing_indexer(dir.path(), &ollama.url);
    let pdf = book();

    idx.index_documents(std::slice::from_ref(&pdf)).unwrap();
    idx.index_documents(std::slice::from_ref(&pdf)).unwrap();

    assert_eq!(ollama.calls(), 1);
}

#[test]
fn a_pdf_with_no_text_is_not_read_again_on_every_index() {
    let ollama = generate_answering(SUMMARY);
    let dir = tempfile::tempdir().unwrap();
    let (idx, _) = summarizing_indexer(dir.path(), &ollama.url);
    let mut blank = book();
    blank.text = String::new();
    blank.content_hash = Document::content_hash(&blank.text);

    idx.index_documents(std::slice::from_ref(&blank)).unwrap();
    let again = idx.index_documents(std::slice::from_ref(&blank)).unwrap();

    assert_eq!(again.skipped, 1);
    assert_eq!(again.updated, 0);
}

#[test]
fn the_chat_model_is_required_when_pdfs_are_summarized() {
    let mut cfg = Config::default();
    cfg.embed.summarize_pdfs = true;
    let models = rhebok::setup::ollama::ollama_models(&cfg);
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
    let both = rhebok::setup::ollama::ollama_models(&cfg);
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
    failures_left: Arc<Mutex<usize>>,
    model_missing: Arc<AtomicBool>,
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
            }
        });
        fake
    }

    fn answer(&self, head: &str, body: &serde_json::Value) -> (&'static str, serde_json::Value) {
        let missing = self.model_missing.load(Ordering::SeqCst);
        let not_found = (
            "404 Not Found",
            serde_json::json!({ "error": "model not found" }),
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
        if head.starts_with("POST /api/show") {
            return if missing {
                not_found
            } else {
                ("200 OK", serde_json::json!({ "details": {} }))
            };
        }
        if head.starts_with("POST /api/generate") {
            self.summaries_asked.fetch_add(1, Ordering::SeqCst);
            if missing {
                return not_found;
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
                return (
                    "500 Internal Server Error",
                    serde_json::json!({ "error": "boom" }),
                );
            }
            return (
                "200 OK",
                serde_json::json!({ "response": SUMMARY, "done_reason": "stop" }),
            );
        }
        not_found
    }

    fn asked(&self) -> usize {
        self.summaries_asked.load(Ordering::SeqCst)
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
}

struct Run {
    stdout: String,
    stderr: String,
}

impl Sandbox {
    fn with(files: &[(&str, Vec<u8>)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let corpus = dir.path().join("corpus");
        std::fs::create_dir_all(&corpus).unwrap();
        for (name, bytes) in files {
            std::fs::write(corpus.join(name), bytes).unwrap();
        }
        let sandbox = Self {
            dir,
            fake: Fake::start(),
        };
        sandbox.summaries(false);
        sandbox
    }

    fn pdf_and_note() -> Self {
        Self::with(&[
            ("a-paper.pdf", fixture("paper.pdf")),
            ("z-note.md", b"# Build\n\nNix builds our code.".to_vec()),
        ])
    }

    fn summaries(&self, on: bool) {
        std::fs::write(
            self.dir.path().join("config.toml"),
            format!(
                "index_transcripts = false\nsources = [\"{}\"]\n\n[embed]\ndimensions = 64\n\
                 summarize_pdfs = {on}\nollama_url = \"{}\"\n",
                self.dir.path().join("corpus").display(),
                self.fake.url
            ),
        )
        .unwrap();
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
    let s = Sandbox::pdf_and_note();
    s.index();
    assert_eq!(s.fake.asked(), 0);

    s.summaries(true);
    let mark = s.fake.embedded_count();
    s.index();
    assert_eq!(s.fake.asked(), 1);
    assert!(summarized(&s.fake.embedded_since(mark)) > 0);

    s.index();
    assert_eq!(s.fake.asked(), 1, "an unchanged PDF is summarized once");

    s.summaries(false);
    let mark = s.fake.embedded_count();
    s.index();
    let after = s.fake.embedded_since(mark);
    assert!(!after.is_empty(), "the PDF is embedded again without it");
    assert_eq!(summarized(&after), 0);

    let mark = s.fake.embedded_count();
    s.index();
    assert!(s.fake.embedded_since(mark).is_empty());
}

#[test]
fn a_build_without_embeddings_gets_its_summaries_at_the_next_index() {
    let s = Sandbox::pdf_and_note();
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
fn a_failed_summary_is_tried_again_at_the_next_index() {
    let s = Sandbox::pdf_and_note();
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
    s.index();
    assert_eq!(s.fake.asked(), 2);
    assert!(summarized(&s.fake.embedded_since(mark)) > 0);

    s.index();
    assert_eq!(s.fake.asked(), 2);
}

#[test]
fn one_failure_stops_summaries_for_the_rest_of_the_run() {
    let s = Sandbox::with(&[
        ("one.pdf", fixture("paper.pdf")),
        ("two.pdf", fixture("two-page.pdf")),
    ]);
    s.summaries(true);
    *s.fake.failures_left.lock().unwrap() = usize::MAX;
    s.index();
    assert_eq!(s.fake.asked(), 1);

    *s.fake.failures_left.lock().unwrap() = 0;
    s.index();
    assert_eq!(
        s.fake.asked(),
        3,
        "both are tried again once the model answers"
    );
}

#[test]
fn pdfs_are_not_read_again_while_the_chat_model_is_missing() {
    let s = Sandbox::pdf_and_note();
    s.summaries(true);
    s.fake.model_missing.store(true, Ordering::SeqCst);
    s.index();
    let asked = s.fake.asked();

    let again = s.index();
    assert_eq!(s.fake.asked(), asked);
    assert!(
        again.stderr.contains("qwen3:4b-instruct"),
        "the run names the missing model: {}",
        again.stderr
    );
}

#[test]
fn a_restored_index_keeps_the_summaries_it_was_built_with() {
    let s = Sandbox::pdf_and_note();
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
    let s = Sandbox::pdf_and_note();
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
fn doctor_checks_agreement_on_a_row_it_can_rebuild_when_pdfs_carry_summaries() {
    let s = Sandbox::pdf_and_note();
    s.summaries(true);
    s.index();
    assert!(s.agreement().starts_with("ok"), "{}", s.agreement());
}

#[test]
fn doctor_trusts_the_index_not_the_config_after_the_setting_changes() {
    let s = Sandbox::pdf_and_note();
    s.summaries(true);
    s.index();
    s.summaries(false);
    let line = s.agreement();
    assert!(line.starts_with("ok"), "{line}");
}

#[test]
fn doctor_skips_agreement_when_every_row_is_a_pdf() {
    let s = Sandbox::with(&[("paper.pdf", fixture("paper.pdf"))]);
    s.summaries(true);
    s.index();
    let line = s.agreement();
    assert!(line.starts_with("--"), "{line}");
}
