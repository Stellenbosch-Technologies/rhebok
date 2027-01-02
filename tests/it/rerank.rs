use crate::common;
use rhebok::contexts::retrieval::rerank::{CrossEncoder, Reranking};
use rhebok::contexts::retrieval::{Retriever, StageReport};
use rhebok::shared::domain::config::{Config, Profile, RerankConfig, ScoreScale, Surface};
use rhebok::shared::domain::hit::Hit;
use rhebok::shared::domain::model::{Document, SourceType};
use rhebok::shared::infrastructure::pack::{Pack, PackBuilder};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const LONG_ENOUGH: Duration = Duration::from_secs(5);

struct StubReranker {
    url: String,
    asked: Arc<Mutex<Vec<serde_json::Value>>>,
}

impl StubReranker {
    fn answering(
        status: &'static str,
        answer: impl Fn(&serde_json::Value) -> String + Send + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut reader = BufReader::new(stream.unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let request = serde_json::from_slice(&body).unwrap();
                let body = answer(&request);
                seen.lock().unwrap().push(request);
                let _ = write!(
                    reader.get_mut(),
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        StubReranker { url, asked }
    }

    fn preferring(word: &'static str) -> Self {
        Self::answering("200 OK", move |request| {
            let results: Vec<serde_json::Value> = request["documents"]
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
                .rev()
                .map(|(index, d)| {
                    let wanted = d.as_str().unwrap().contains(word);
                    let score = if wanted { 1.0 } else { 0.0 };
                    serde_json::json!({ "index": index, "relevance_score": score })
                })
                .collect();
            serde_json::json!({ "results": results }).to_string()
        })
    }

    fn config(&self) -> RerankConfig {
        config_for(&self.url)
    }
}

fn config_for(url: &str) -> RerankConfig {
    RerankConfig {
        url: url.to_string(),
        scale: ScoreScale::Probability,
        weight: 0.9,
        ..RerankConfig::default()
    }
}

fn notes_pack(dir: &std::path::Path) -> Pack {
    let (_d, idx, _calls) = common::setup();
    let docs: Vec<Document> = ["pooling", "baking", "sailing", "welding"]
        .iter()
        .map(|topic| {
            Document::new(
                SourceType::Markdown,
                &format!("file:///{topic}.md"),
                topic,
                &format!("# {topic}\n\nEverything we wrote down about {topic} so far."),
            )
        })
        .collect();
    idx.index_documents(&docs).unwrap();
    PackBuilder::new(dir, "fake@4", 4)
        .rows(idx.store().all_rows_for_pack().unwrap())
        .build()
        .unwrap();
    Pack::open(dir, "fake@4", 4).unwrap()
}

fn search(rerank: RerankConfig, gate: f32) -> (Vec<Hit>, StageReport) {
    let dir = tempfile::tempdir().unwrap();
    let cfg = Config {
        rerank,
        ..Config::default()
    };
    let mut profile: Profile = cfg.tier(1);
    profile.budget_ms = 0;
    profile.mmr_lambda = 1.0;
    Retriever::packed(
        notes_pack(dir.path()),
        Box::new(common::FakeEmbedder {
            calls: Default::default(),
            queries: Default::default(),
        }),
    )
    .with_reranking(Reranking::configured(&cfg.rerank, Surface::Hook))
    .build()
    .unwrap()
    .search_gated_with_report("what did we write about it", &profile, gate)
    .unwrap()
}

fn titles(hits: &[Hit]) -> Vec<&str> {
    hits.iter().map(|h| h.title.as_str()).collect()
}

#[test]
fn the_passage_the_reranker_prefers_comes_first() {
    for word in ["pooling", "baking", "sailing", "welding"] {
        let stub = StubReranker::preferring(word);
        let (hits, report) = search(stub.config(), 0.0);
        assert_eq!(titles(&hits)[0], word, "{:?}", titles(&hits));
        assert_eq!(hits.len(), 4);
        assert!(report.stages_run.contains(&"rerank"));
        assert_eq!(report.rerank_unavailable, None);
    }
}

#[test]
fn the_reranked_gate_replaces_the_caller_s_gate() {
    let stub = StubReranker::preferring("sailing");
    let mut cfg = stub.config();
    cfg.hook_threshold = 0.5;
    let (hits, report) = search(cfg, 0.999_9);
    assert_eq!(titles(&hits), ["sailing"]);
    assert_eq!(report.reranked_gate, Some(0.5));
}

#[test]
fn a_search_without_a_gate_stays_without_one() {
    let mut cfg = StubReranker::preferring("sailing").config();
    cfg.hook_threshold = 1.0;
    let (hits, report) = search(cfg, 0.0);
    assert_eq!(hits.len(), 4);
    assert_eq!(report.reranked_gate, None);
}

#[test]
fn a_reranker_that_cannot_answer_leaves_order_and_gate_alone_and_says_why() {
    let (usual, _) = search(RerankConfig::default(), 0.5);
    let broken = [
        config_for("http://127.0.0.1:1"),
        StubReranker::answering("500 Internal Server Error", |_| "{}".into()).config(),
        StubReranker::answering("200 OK", |_| "not json".into()).config(),
        StubReranker::answering("200 OK", |_| {
            r#"{"results":[{"index":0,"relevance_score":1.0}]}"#.into()
        })
        .config(),
    ];
    for mut cfg in broken {
        cfg.hook_threshold = 1.0;
        let (hits, report) = search(cfg, 0.5);
        assert_eq!(titles(&hits), titles(&usual));
        assert_eq!(hits[0].relevance, usual[0].relevance);
        assert!(report.rerank_unavailable.is_some());
        assert_eq!(report.reranked_gate, None);
        assert!(!report.stages_run.contains(&"rerank"));
    }
}

#[test]
fn with_no_url_nothing_is_asked_and_nothing_is_reported() {
    let (_, report) = search(RerankConfig::default(), 0.5);
    assert!(!report.stages_run.contains(&"rerank"));
    assert_eq!(report.rerank_unavailable, None);
}

#[test]
fn the_reranker_reads_the_title_with_the_text() {
    let stub = StubReranker::preferring("sailing");
    search(stub.config(), 0.0);
    let asked = stub.asked.lock().unwrap();
    assert_eq!(asked[0]["query"], "what did we write about it");
    assert_eq!(asked[0]["model"], "bge-reranker-v2-m3");
    let documents = asked[0]["documents"].as_array().unwrap();
    assert_eq!(documents.len(), 4);
    assert!(documents.iter().all(|d| {
        let (heading, text) = d.as_str().unwrap().split_once('\n').unwrap();
        !heading.is_empty() && text.contains("Everything we wrote down")
    }));
}

#[test]
fn logits_become_probabilities_and_keep_the_passage_they_belong_to() {
    let stub = StubReranker::answering("200 OK", |_| {
        r#"{"results":[{"index":1,"relevance_score":4.0},{"index":0,"relevance_score":0.0}]}"#
            .into()
    });
    let mut cfg = stub.config();
    cfg.scale = ScoreScale::Logit;
    let scores = CrossEncoder::new(&cfg)
        .score("q", &["a".into(), "b".into()], LONG_ENOUGH)
        .unwrap();
    assert_eq!(scores[0], 0.5);
    assert!((scores[1] - 0.982).abs() < 0.001, "{scores:?}");
}

#[test]
fn a_score_that_is_no_probability_is_refused_with_the_setting_to_change() {
    let stub = StubReranker::answering("200 OK", |_| {
        r#"{"results":[{"index":0,"relevance_score":4.0}]}"#.into()
    });
    let refused = CrossEncoder::new(&stub.config())
        .score("q", &["a".into()], LONG_ENOUGH)
        .unwrap_err();
    assert!(format!("{refused:#}").contains("scale = \"logit\""));
}

#[test]
fn a_slow_reranker_is_given_up_on_in_the_time_allowed() {
    let stub = StubReranker::answering("200 OK", |_| {
        std::thread::sleep(Duration::from_secs(20));
        "{}".into()
    });
    let started = std::time::Instant::now();
    let given_up =
        CrossEncoder::new(&stub.config()).score("q", &["a".into()], Duration::from_millis(100));
    assert!(given_up.is_err());
    assert!(started.elapsed() < Duration::from_secs(10));
}

fn why_not_reranked(cfg: &RerankConfig) -> String {
    Reranking::configured(cfg, Surface::Hook)
        .unwrap()
        .blend_into("a question", &mut [], LONG_ENOUGH)
        .unwrap_err()
        .to_string()
}

#[test]
fn a_reranker_that_is_down_is_started_only_when_rhebok_runs_it() {
    let mut cfg = config_for("http://127.0.0.1:1/not-a-place-to-start-one");
    assert!(why_not_reranked(&cfg).contains("did not rerank"));
    cfg.start_server = true;
    let why = why_not_reranked(&cfg);
    assert!(why.contains("rhebok cannot start a server there"), "{why}");
}

#[test]
fn a_reranker_that_is_loading_says_so() {
    let stub = StubReranker::answering("503 Service Unavailable", |_| "{}".to_string());
    let why = why_not_reranked(&stub.config());
    assert!(why.contains("still loading its model"), "{why}");
}
