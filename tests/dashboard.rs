mod common;
use std::io::{Read, Write};
use std::sync::{Mutex, OnceLock};

/// Guards the process-global `RHEBOK_DB` env var for the duration of any
/// request that depends on it resolving to a particular database.
///
/// `Config::db_path()` (and so `IndexReader::open`) reads `RHEBOK_DB`
/// fresh on every request, from whichever server thread happens to be
/// handling it — see the doc comment on `server_over_temp_corpus`. That is
/// fine as long as the value never changes. The store-unopenable test below
/// has to change it, if only for the one request it's testing, so every test
/// in this file that issues a request depending on `RHEBOK_DB` takes this
/// lock first — otherwise a request from one test could resolve against the
/// database another test just pointed the env var at.
static ENV_GUARD: Mutex<()> = Mutex::new(());

fn get(addr: std::net::SocketAddr, path: &str) -> (u16, String) {
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut buf = String::new();
    s.read_to_string(&mut buf).unwrap();
    let status: u16 = buf.split_whitespace().nth(1).unwrap().parse().unwrap();
    let body = buf.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

/// A server over a fresh temp corpus, shared by every test in this file.
///
/// `RHEBOK_DB` (and, since Task 5, `RHEBOK_CONFIG`) are process-global env
/// vars, so two independently-initialized fixtures in one test binary would
/// race to set them out from under each other (tests run on separate threads
/// by default). Worse than a simple race: `/api/graph` and `/api/search`
/// resolve their store path via `Config::db_path()` at REQUEST time, not at
/// server-start time — so even a server built from its own `Config` would
/// still answer with whatever database `RHEBOK_DB` currently names, process-
/// wide. Two live servers pointed at two different databases cannot both be
/// correct while they share one env var. So there is exactly one server:
/// a single `OnceLock` builds one corpus, sets the env vars once, and every
/// test in this file — old and new — talks to the same instance.
///
/// The corpus is indexed through the real `OllamaEmbedder` against
/// `common::fake_ollama()` rather than `common::FakeEmbedder`, so that
/// `/api/search` (Task 5) can embed its query through the same stub the
/// documents were embedded with, no live model and no network. The `TempDir`
/// lives inside the `OnceLock` for the rest of the process; it is never
/// dropped, but that only leaks one temp directory per test binary run, and
/// the server thread itself already lives for the process.
fn server_over_temp_corpus() -> std::net::SocketAddr {
    static SERVER: OnceLock<(tempfile::TempDir, std::net::SocketAddr)> = OnceLock::new();
    let (_dir, addr) = SERVER.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let ollama = common::fake_ollama();
        let cfg_path = dir.path().join("config.toml");
        std::fs::write(&cfg_path, format!("[embed]\nollama_url = \"{ollama}\"\n")).unwrap();
        // SAFETY: this OnceLock guarantees these env vars are set exactly
        // once for the whole process, before any test reads them.
        unsafe { std::env::set_var("RHEBOK_CONFIG", &cfg_path) };
        unsafe { std::env::set_var("RHEBOK_DB", &db) };
        let cfg = rhebok::shared::domain::config::Config::load();
        {
            let store =
                rhebok::shared::infrastructure::store::IndexWriter::open(&db, cfg.embed.dimensions)
                    .unwrap();
            let idx = rhebok::contexts::corpus::Indexer::new(
                store,
                Box::new(rhebok::contexts::embedding::OllamaEmbedder::new(&cfg.embed)),
                cfg.clone(),
            );
            let doc = rhebok::shared::domain::model::Document::new(
                rhebok::shared::domain::model::SourceType::Markdown,
                "file:///n/a.md",
                "Alpha",
                "# Alpha\n\n## Pooling\n\nPgBouncer runs in transaction mode.",
            );
            idx.index_documents(std::slice::from_ref(&doc)).unwrap();
        }

        {
            let model_id = rhebok::contexts::embedding::Embedder::model_id(
                &rhebok::contexts::embedding::OllamaEmbedder::new(&cfg.embed),
            );
            let store =
                rhebok::shared::infrastructure::store::IndexReader::open(&db, cfg.embed.dimensions)
                    .unwrap();
            let rows = store.all_rows_for_pack().unwrap();
            rhebok::shared::infrastructure::pack::PackBuilder::new(
                &db,
                &model_id,
                cfg.embed.dimensions,
            )
            .rows(rows)
            .build()
            .unwrap();
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let source = rhebok::interfaces::http::ConfigSource::File(cfg_path);
        let agents = agent_env(dir.path());
        std::thread::spawn(move || {
            rhebok::interfaces::http::serve_on_with_agents(source, listener, Some(agents))
        });
        (dir, addr)
    });
    *addr
}

#[test]
fn stats_reports_the_real_index_and_unknown_api_paths_404() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let (status, body) = get(addr, "/api/stats");
    assert_eq!(status, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["documents"], 1);
    assert!(v["chunks"].as_u64().unwrap() >= 1);
    assert_eq!(v["by_source"]["markdown"], 1);

    let (status, _) = get(addr, "/api/nope");
    assert_eq!(status, 404);

    // Unknown non-API paths serve the SPA shell (client-side routing).
    let (status, body) = get(addr, "/anything");
    assert_eq!(status, 200);
    assert!(body.contains("<"), "must serve HTML");
}

#[test]
fn stats_says_what_the_last_bench_measured_and_which_tier_each_surface_runs() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    rhebok::contexts::evaluation::bench::write_report(
        &rhebok::contexts::evaluation::bench::BenchReport {
            provenance: Some(rhebok::contexts::evaluation::bench::Provenance {
                golden_sha256: rhebok::contexts::evaluation::bench::golden_sha256(
                    "[[case]]\nquery = \"q\"\n",
                ),
                cases: 41,
                documents: Some(9),
                chunks: Some(77),
                memories: Some(0),
                no_graph: Some(false),
                project: None,
                keep_footprint: Some(false),
            }),
            tiers: vec![rhebok::contexts::evaluation::bench::BenchTier {
                tier: "fast".into(),
                recall_at_5: 0.5,
                p50_ms: 40,
                p95_ms: 90,
                absent: vec![],
            }],
            several: vec![],
        },
    )
    .unwrap();
    let (status, body) = get(addr, "/api/stats");
    std::fs::remove_file(rhebok::contexts::evaluation::bench::report_path()).unwrap();
    assert_eq!(status, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["bench"][0]["tier"], "fast");
    assert_eq!(v["bench_provenance"]["cases"], 41);
    assert_eq!(v["bench_provenance"]["documents"], 9);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let at = v["bench_at"]
        .as_u64()
        .expect("bench_at is the report's mtime");
    assert!(
        now.abs_diff(at) < 600,
        "bench_at {at} is not near now {now}"
    );
    assert_eq!(v["tiers"]["hook"], 1);
    assert_eq!(v["tiers"]["mcp"], 3);
    assert!(v["hook_threshold"].as_f64().unwrap() > 0.0);
}

#[test]
fn stats_list_the_pdfs_waiting_for_the_ocr_pass_apart_from_skipped_files() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let cfg = rhebok::shared::domain::config::Config::load();
    let db = rhebok::shared::domain::config::Config::db_path();
    let set = |v: &str| {
        rhebok::shared::infrastructure::store::IndexWriter::open(&db, cfg.embed.dimensions)
            .unwrap()
            .set_meta("ocr_pending", v)
            .unwrap()
    };
    set(r#"["/h/scans/receipt.pdf"]"#);
    let (_, stats) = get(addr, "/api/stats");
    set("[]");

    let stats: serde_json::Value = serde_json::from_str(&stats).unwrap();
    assert_eq!(stats["ocr_pending"][0], "/h/scans/receipt.pdf");
    assert_eq!(stats["skipped"].as_array().map(Vec::len), Some(0));
}

#[test]
fn skipped_files_carry_their_kind_and_the_ignore_preview_counts_them() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let cfg = rhebok::shared::domain::config::Config::load();
    let db = rhebok::shared::domain::config::Config::db_path();
    let skipped = serde_json::json!([
        { "path": "/h/p/s/subagents/workflows/wf_1/journal.jsonl", "kind": "empty", "detail": "empty transcript" },
        { "path": "/h/notes/locked.md", "kind": "unreadable", "detail": "reading: denied",
          "io": { "kind": "PermissionDenied", "os_error": 13 } },
    ]);
    let set = |v: &str| {
        rhebok::shared::infrastructure::store::IndexWriter::open(&db, cfg.embed.dimensions)
            .unwrap()
            .set_meta("skipped", v)
            .unwrap()
    };
    set(&skipped.to_string());
    let (_, stats) = get(addr, "/api/stats");
    let (_, glob) = get(
        addr,
        "/api/ignore/preview?pattern=workflows%2F*%2Fjournal.jsonl",
    );
    let (_, bad) = get(addr, "/api/ignore/preview?pattern=notes%2Fdrafts");
    set("[]");

    let stats: serde_json::Value = serde_json::from_str(&stats).unwrap();
    assert_eq!(stats["skipped"][1]["io"]["os_error"], 13);
    assert_eq!(stats["skipped"][0]["kind"], "empty");
    assert_eq!(stats["skipped_ignored"], 0);
    let glob: serde_json::Value = serde_json::from_str(&glob).unwrap();
    assert_eq!(glob["matches"], 1);
    assert_eq!(glob["of"], 2);
    assert!(glob["error"].is_null());
    let bad: serde_json::Value = serde_json::from_str(&bad).unwrap();
    assert!(
        bad["error"].as_str().unwrap().contains("relative path"),
        "{bad}"
    );
}

#[test]
fn progress_is_idle_when_no_index_runs() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let (status, body) = get(addr, "/api/progress");
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["idle"],
        true
    );
}

#[test]
fn graph_endpoint_serves_the_snapshot() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let (status, body) = get(addr, "/api/graph");
    assert_eq!(status, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["nodes"].as_array().unwrap().len(), 1);
    assert_eq!(v["nodes"][0]["title"], "Alpha");
}

#[test]
fn search_endpoint_explains_the_pipeline() {
    // The server embeds through HTTP like the real binary, so the corpus and
    // the query go through the fake Ollama — no network, no live model.
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let (status, body) = get(addr, "/api/search?q=pgbouncer%20transaction&tier=1");
    assert_eq!(status, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    let stages: Vec<&str> = v["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert!(stages.contains(&"vector"), "stages were {stages:?}");
    assert!(v["threshold"].as_f64().unwrap() > 0.0);
    assert!(v["fused"].as_array().is_some());
}

#[test]
fn a_question_too_short_for_the_hook_says_how_many_words_the_hook_needs() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let answer = |question: &str| -> serde_json::Value {
        let (status, body) = get(addr, &format!("/api/search?q={question}&tier=1"));
        assert_eq!(status, 200);
        serde_json::from_str(&body).unwrap()
    };
    let short = answer("pgbouncer%20transaction%20mode");
    assert_eq!(short["words_needed"], 4);
    assert!(short["fused"].as_array().is_some());
    let long = answer("does%20pgbouncer%20run%20in%20transaction%20mode");
    assert!(long.get("words_needed").is_none(), "{long}");
}

#[test]
fn every_search_hit_names_the_section_it_came_from_and_bm25_keeps_its_own_score() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let (status, body) = get(addr, "/api/search?q=pgbouncer%20transaction&tier=1");
    assert_eq!(status, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    let stage = |name: &str| -> Vec<serde_json::Value> {
        v["stages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .and_then(|s| s["hits"].as_array().cloned())
            .unwrap_or_default()
    };
    let every_hit: Vec<serde_json::Value> = v["stages"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["hits"].as_array().cloned().unwrap_or_default())
        .chain(v["fused"].as_array().cloned().unwrap_or_default())
        .collect();
    assert!(
        !every_hit.is_empty(),
        "the query must find the one note: {v}"
    );
    assert!(
        every_hit.iter().all(|h| h["heading"] == "Pooling"),
        "every hit must carry its chunk's heading path, not only the document title: {v}"
    );
    let bm25 = stage("bm25");
    assert!(!bm25.is_empty(), "tier 1 runs BM25: {v}");
    assert!(
        bm25.iter()
            .all(|h| h["score"].as_f64().unwrap() > 0.0 && h["relevance"] == 0.0),
        "a BM25 hit carries its own positive score and an unmeasured relevance: {v}"
    );
}

#[test]
fn search_endpoint_returns_200_with_an_error_payload_when_ollama_is_unreachable() {
    // Ollama down is an expected runtime state, not a server failure: the
    // client must be able to show a banner on the search tab while stats,
    // graph and progress keep working elsewhere — which means 200, not 503.
    //
    // This reuses the shared corpus's database (`RHEBOK_DB` is fixed for the
    // whole binary — see `server_over_temp_corpus`) but serves it from a
    // second, independent listener whose `Config` points `ollama_url` at a
    // closed port. `search()` resolves the store via the env var (shared,
    // untouched here) but embeds through whichever `Config` its own server
    // thread was started with, so this does not race the shared server's
    // `RHEBOK_CONFIG`.
    server_over_temp_corpus(); // ensure RHEBOK_DB is set and the corpus exists
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let dead = {
        // Bind then drop: the port is free but nothing answers on it, so a
        // connection to it fails immediately instead of timing out.
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let mut cfg = rhebok::shared::domain::config::Config::load();
    cfg.embed.ollama_url = format!("http://{dead}");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || rhebok::interfaces::http::serve_on(cfg, listener));

    let (status, body) = get(addr, "/api/search?q=pgbouncer&tier=0");
    assert_eq!(status, 200, "ollama-down must not surface as an HTTP error");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["error"], "embedding model unavailable");
}

/// The boundary between the two tests around this one. A fresh `rhebok index`
/// run over zero documents is a real state (a new install, or a corpus whose
/// every document was skipped) — it still publishes a pack, with zero rows —
/// so the search endpoint must answer with an empty pipeline, not an error:
/// neither a 503 nor an embedding banner, but a successful search that found
/// nothing.
#[test]
fn a_fresh_empty_index_is_an_empty_answer_not_an_outage() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let good_db = std::env::var("RHEBOK_DB").unwrap();
    let cfg = rhebok::shared::domain::config::Config::load();
    let model_id = rhebok::contexts::embedding::Embedder::model_id(
        &rhebok::contexts::embedding::OllamaEmbedder::new(&cfg.embed),
    );
    let empty_db = tempfile::tempdir().unwrap();
    rhebok::shared::infrastructure::pack::PackBuilder::new(
        empty_db.path(),
        &model_id,
        cfg.embed.dimensions,
    )
    .rows(Vec::new())
    .build()
    .unwrap();

    // SAFETY: `_guard` holds ENV_GUARD for the whole window `RHEBOK_DB` names
    // this database, so no concurrent test resolves against it.
    unsafe { std::env::set_var("RHEBOK_DB", empty_db.path()) };
    let result = get(addr, "/api/search?q=pgbouncer%20transaction&tier=1");
    unsafe { std::env::set_var("RHEBOK_DB", &good_db) };

    let (status, body) = result;
    assert_eq!(
        status, 200,
        "an empty index is not a server failure: {body}"
    );
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(
        v["error"].is_null(),
        "no error payload — a fresh, empty pack must answer cleanly: {body}"
    );
    assert_eq!(v["fused"].as_array().unwrap().len(), 0);
    assert_eq!(v["injected"].as_array().unwrap().len(), 0);
}

#[test]
fn search_endpoint_returns_503_when_the_store_itself_is_unopenable() {
    // Proves the split Task 5's review fixed in `search()`: a store that
    // will not open (here: no index at the path `RHEBOK_DB` names — the same
    // failure `IndexReader::open` returns during the shadow-swap rename
    // window) must propagate to `json_result`'s 503 path, not get folded
    // into the 200 "embedding model unavailable" banner that's reserved for
    // embedding/retrieval failure. Before the fix, `search()` chained
    // `retrieve_for` (which opens the store) and `search_explained` with a
    // single `.and_then`, so a store-open failure was misreported as
    // "embedding model unavailable" too — a lie: Ollama was never asked anything.
    //
    // No separate server instance is needed here, unlike the
    // ollama-unreachable test above: `ollama_url` is bound into each
    // server's own `Config` at construction time, so testing it requires a
    // second server built with a different `Config`. The store path is not
    // — `Config::db_path()` re-reads the process-global `RHEBOK_DB` on every
    // request, regardless of which server's thread is handling it (see the
    // doc comment on `server_over_temp_corpus`) — so flipping `RHEBOK_DB` and
    // hitting the existing shared server's `addr` exercises the same code
    // path a second server would.
    let addr = server_over_temp_corpus(); // ensure RHEBOK_DB is set and the corpus exists
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let good_db = std::env::var("RHEBOK_DB").unwrap();
    let empty = tempfile::tempdir().unwrap();

    // SAFETY: `_guard` holds ENV_GUARD for the entire window `RHEBOK_DB`
    // names a path with no index, so no concurrently-running test's request
    // can be resolved against it instead of the real corpus.
    unsafe { std::env::set_var("RHEBOK_DB", empty.path()) };
    let result = get(addr, "/api/search?q=anything");
    unsafe { std::env::set_var("RHEBOK_DB", &good_db) };

    let (status, body) = result;
    assert_eq!(
        status, 503,
        "store-unopenable must not be reported as embedding-unavailable"
    );
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    let error = v["error"].as_str().unwrap();
    assert!(
        error.contains("no index"),
        "expected the store's own error, got {error:?}"
    );
}

/// `/api/graph` reports the edge's real `kind`, not the literal "links_to".
///
/// `graph_snapshot` hardcoded that string, so every LINKS_TO edge looked like a
/// wikilink however it was written. This was the reader that had to be fixed, because the dashboard is the only way to verify
/// by inspection that typed edges exist at all.
#[test]
fn the_graph_api_reports_an_edges_real_kind_not_a_hardcoded_label() {
    let t = tempfile::tempdir().unwrap();
    let db = t.path().join("db");
    let store = rhebok::shared::infrastructure::store::IndexWriter::open(&db, 4).unwrap();

    for (id, title) in [("old", "Ant"), ("new", "Maven")] {
        let mut d = rhebok::shared::domain::model::Document::new(
            rhebok::shared::domain::model::SourceType::Markdown,
            &format!("file:///{id}.md"),
            title,
            "body",
        );
        d.id = id.to_string();
        store.upsert_document(&d).unwrap();
    }
    store.link_documents("old", "new", "wikilink").unwrap();
    store.link_documents("old", "new", "superseded-by").unwrap();

    let snap = store.graph_snapshot().unwrap();
    let kinds: std::collections::HashSet<&str> =
        snap.edges.iter().map(|e| e.kind.as_str()).collect();

    assert!(
        kinds.contains("superseded-by"),
        "a typed edge must reach the dashboard under its own name; got {kinds:?}"
    );
    assert!(
        kinds.contains("wikilink"),
        "and a plain wikilink must say `wikilink`, not the table name; got {kinds:?}"
    );
    assert!(
        !kinds.contains("links_to"),
        "`links_to` is the TABLE, never a kind value — emitting it means the \
         hardcoded label came back; got {kinds:?}"
    );
}

/// The detail endpoint answers for a real document and reports a missing one
/// as a 200 payload, not as the 503 that means "retry".
#[test]
fn document_endpoint_serves_one_document_and_names_a_missing_one() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let (status, graph) = get(addr, "/api/graph");
    assert_eq!(status, 200);
    let g: serde_json::Value = serde_json::from_str(&graph).unwrap();
    let id = g["nodes"][0]["id"]
        .as_str()
        .expect("fixture has a document");

    let (status, body) = get(addr, &format!("/api/document?id={id}"));
    assert_eq!(status, 200);
    let d: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(d["id"].as_str(), Some(id));
    assert!(
        !d["uri"].as_str().unwrap().is_empty(),
        "uri is the field the panel exists to show"
    );
    // NOT `> 0`: a store-wide count is also > 0, so that version passes with
    // `document_detail`'s `WHERE d.id = $id` deleted. Pinned against the number
    // the graph payload already reports for this same document, which also
    // makes the two surfaces contradicting each other a test failure.
    assert_eq!(
        d["chunks"].as_u64(),
        g["nodes"][0]["chunks"].as_u64(),
        "the panel and the graph must report the same chunk count for one document"
    );

    // A document id that is not in the store is an ORDINARY client state (a
    // stale graph payload), so it must not take the 503 path — the SPA
    // retries a 503 and then tells the user the index is busy.
    let (status, body) = get(addr, "/api/document?id=no-such-document");
    assert_eq!(status, 200, "a missing document is not an outage");
    assert!(body.contains("unknown document"), "got: {body}");
}

/// `server_over_temp_corpus` indexes exactly one document, so a store-wide
/// chunk count and this-document's chunk count are numerically identical
/// there — the test above cannot, on its own, tell `document_detail`'s
/// chunks query apart from one with `WHERE d.id = $id` dropped (mutation-
/// tested: it does not fail when that clause is removed). This test builds
/// an isolated store with two documents carrying DIFFERENT chunk counts so
/// the two queries diverge and the WHERE clause has something to prove.
#[test]
fn document_detail_chunk_count_is_scoped_to_its_own_document() {
    let t = tempfile::tempdir().unwrap();
    let db = t.path().join("db");
    let store = rhebok::shared::infrastructure::store::IndexWriter::open(&db, 4).unwrap();

    for (id, title, n) in [("solo", "Solo", 1usize), ("busy", "Busy", 3usize)] {
        let mut d = rhebok::shared::domain::model::Document::new(
            rhebok::shared::domain::model::SourceType::Markdown,
            &format!("file:///{id}.md"),
            title,
            "body",
        );
        d.id = id.to_string();
        store.upsert_document(&d).unwrap();
        let chunks: Vec<_> = (0..n)
            .map(|ord| rhebok::shared::domain::model::Chunk {
                id: rhebok::shared::domain::model::Chunk::id(&d.id, ord as i64),
                doc_id: d.id.clone(),
                ord: ord as i64,
                text: format!("chunk {ord}"),
                embed_text: format!("chunk {ord}"),
                heading_path: String::new(),
                page_no: None,
            })
            .collect();
        let vecs = vec![Vec::new(); n];
        store.insert_chunks(&d.id, &chunks, &vecs).unwrap();
    }
    // One wikilink, `busy` -> `solo`, so the two documents disagree on
    // inbound count too — the same reasoning as the chunk fixture above
    // applies to `document_detail`'s inbound query: `solo`'s asserted 1 and
    // `busy`'s asserted 0 can only both hold if the query is actually scoped
    // by `WHERE d.id = $id`. Drop that clause and the single wikilink in the
    // store leaks into BOTH documents' counts identically (both would read
    // 1), which this test's two different expected values is what catches.
    store.link_documents("busy", "solo", "wikilink").unwrap();

    let solo = store.document_detail("solo").unwrap().expect("solo exists");
    assert_eq!(
        solo.chunks, 1,
        "must count only `solo`'s own chunk, not every chunk in the store"
    );
    assert_eq!(
        solo.inbound, 1,
        "must count only wikilinks that target `solo`, not every wikilink in the store"
    );
    let busy = store.document_detail("busy").unwrap().expect("busy exists");
    assert_eq!(busy.chunks, 3);
    assert_eq!(busy.inbound, 0, "`busy` has no inbound wikilink");
}

#[test]
fn stats_carry_memory_counts() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let (status, body) = get(addr, "/api/stats");
    assert_eq!(status, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(v["memory"].is_object(), "{v}");
}

fn post(addr: std::net::SocketAddr, path: &str, origin: Option<&str>) -> (u16, String) {
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    let origin = origin
        .map(|o| format!("Origin: {o}\r\n"))
        .unwrap_or_default();
    write!(
        s,
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\n{origin}Content-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut buf = String::new();
    s.read_to_string(&mut buf).unwrap();
    let status: u16 = buf.split_whitespace().nth(1).unwrap().parse().unwrap();
    let body = buf.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

fn post_body(
    addr: std::net::SocketAddr,
    path: &str,
    origin: Option<&str>,
    body: &str,
) -> (u16, String) {
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    let origin = origin
        .map(|o| format!("Origin: {o}\r\n"))
        .unwrap_or_default();
    write!(
        s,
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\n{origin}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut buf = String::new();
    s.read_to_string(&mut buf).unwrap();
    let status: u16 = buf.split_whitespace().nth(1).unwrap().parse().unwrap();
    let out = buf.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, out)
}

fn root_of_shared_db() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("RHEBOK_DB").unwrap())
        .parent()
        .unwrap()
        .to_path_buf()
}

struct RemoveOnDrop(std::path::PathBuf);
impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn post_is_405_everywhere_but_the_update_route() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let (status, _) = post(addr, "/api/stats", None);
    assert_eq!(status, 405);
    let (status, _) = post(addr, "/api/search?q=x", None);
    assert_eq!(status, 405);
}

#[test]
fn update_is_refused_from_a_foreign_origin_under_an_index_lock_and_while_running() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let root = root_of_shared_db();
    let lock = std::path::PathBuf::from(std::env::var("RHEBOK_DB").unwrap()).with_extension("lock");
    std::fs::write(&lock, std::process::id().to_string()).unwrap();

    let (status, body) = post(addr, "/api/update", Some("http://evil.example"));
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("origin"), "{body}");

    let (status, body) = post(
        addr,
        "/api/update",
        Some(&format!("http://127.0.0.1:{}", addr.port())),
    );
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("index"), "{body}");
    std::fs::remove_file(&lock).unwrap();

    let live = serde_json::json!({ "pid": std::process::id(), "started_at": 0, "from": "1.0.0", "to": "2.0.0", "phase": "downloading", "message": "x", "done": false, "ok": null });
    std::fs::write(root.join("update.status"), live.to_string()).unwrap();
    let (status, body) = post(addr, "/api/update", None);
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("already running"), "{body}");

    let (status, body) = get(addr, "/api/version");
    assert_eq!(status, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["installed"], env!("CARGO_PKG_VERSION"));
    assert_eq!(v["update"]["phase"], "downloading");
    std::fs::remove_file(root.join("update.status")).unwrap();
}

#[test]
fn a_finished_update_to_the_running_version_is_not_reported_again() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let root = root_of_shared_db();
    let finished_to = |to: &str| serde_json::json!({ "pid": 9_999_999, "started_at": 0, "from": "0.0.1", "to": to, "phase": "done", "message": "updated", "done": true, "ok": true });

    std::fs::write(
        root.join("update.status"),
        finished_to(env!("CARGO_PKG_VERSION")).to_string(),
    )
    .unwrap();
    let (status, body) = get(addr, "/api/version");
    assert_eq!(status, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(
        v["update"].is_null(),
        "a process already running the version it was updated to has nothing left to restart: {v}"
    );

    std::fs::write(
        root.join("update.status"),
        finished_to("99.0.0").to_string(),
    )
    .unwrap();
    let (status, body) = get(addr, "/api/version");
    assert_eq!(status, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        v["update"]["to"], "99.0.0",
        "a process still running the old version must keep asking for a restart: {v}"
    );
    std::fs::remove_file(root.join("update.status")).unwrap();
}

#[test]
fn memories_endpoint_serves_the_pack_and_names_a_broken_one() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let (status, body) = get(addr, "/api/memories");
    assert_eq!(status, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(v["memories"].is_array(), "{v}");
    assert!(
        v["unavailable"].is_null(),
        "an empty store is not an unavailable one: {v}"
    );

    let root = root_of_shared_db().join("memory");
    let pack = root.join("pack");
    std::fs::create_dir_all(&pack).unwrap();
    let _cleanup = RemoveOnDrop(pack.clone());
    std::fs::write(pack.join("pack.rec"), b"{}").unwrap();
    std::fs::write(pack.join("pack.recidx"), b"abc").unwrap();
    let (status, body) = get(addr, "/api/memories");
    assert_eq!(status, 200, "a broken pack must not fail the request");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(
        v["unavailable"]
            .as_str()
            .unwrap_or("")
            .contains("pack.recidx"),
        "a broken pack must be named, not read back as no memories: {v}"
    );
}

#[test]
fn version_reflects_the_cached_check() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let root = root_of_shared_db();
    rhebok::contexts::installation::update::UpdateCheck {
        installed: env!("CARGO_PKG_VERSION").into(),
        latest: Some("99.0.0".into()),
        url: Some("http://x/rel".into()),
        checked_at: 123,
        error: None,
    }
    .write(&root.join("update.json"))
    .unwrap();
    let (status, body) = get(addr, "/api/version");
    assert_eq!(status, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["latest"], "99.0.0");
    assert_eq!(v["update_available"], "99.0.0");
    assert_eq!(v["checked_at"], 123);
    assert_eq!(v["no_release"], false);
    assert!(v["update"].is_null());

    rhebok::contexts::installation::update::UpdateCheck {
        installed: env!("CARGO_PKG_VERSION").into(),
        latest: None,
        url: None,
        checked_at: 456,
        error: None,
    }
    .write(&root.join("update.json"))
    .unwrap();
    let (status, body) = get(addr, "/api/version");
    assert_eq!(status, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["no_release"], true, "{v}");
    assert!(v["error"].is_null(), "{v}");
    assert!(v["update_available"].is_null(), "{v}");
    std::fs::remove_file(root.join("update.json")).unwrap();
}

#[test]
fn the_graph_carries_memory_nodes_and_their_real_edges() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let root = root_of_shared_db().join("memory");
    let _cleanup = RemoveOnDrop(root.clone());
    let cfg = rhebok::shared::domain::config::Config::load();

    let mut scoped = crate::common::memory::Remember {
        kind: rhebok::contexts::memory::MemoryKind::Fact,
        text: "The notes vault lives under the home notes folder.".into(),
        title: None,
        project: Some(std::path::PathBuf::from("/Users/x/repo")),
        confidence: 100,
        origin: rhebok::contexts::memory::Origin::User,
        session: None,
        source_hash: None,
        source_stamp: None,
        created: None,
    };
    crate::common::memory::remember_at(
        &root,
        &cfg,
        Box::new(rhebok::contexts::embedding::OllamaEmbedder::new(&cfg.embed)),
        scoped.clone(),
    )
    .unwrap();
    scoped.kind = rhebok::contexts::memory::MemoryKind::Episode;
    scoped.text = "Worked on the pack format and decided against a bump.".into();
    scoped.project = None;
    scoped.session = Some("claude-session:///tmp/sess-alpha.jsonl".into());
    crate::common::memory::remember_at(
        &root,
        &cfg,
        Box::new(rhebok::contexts::embedding::OllamaEmbedder::new(&cfg.embed)),
        scoped,
    )
    .unwrap();

    let (status, body) = get(addr, "/api/graph");
    assert_eq!(status, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    let nodes = v["nodes"].as_array().unwrap();
    let mems: Vec<&serde_json::Value> = nodes
        .iter()
        .filter(|n| n["source_type"] == "memory")
        .collect();
    assert_eq!(mems.len(), 2, "both memories must be nodes: {v}");
    assert!(mems.iter().any(|n| n["memory_kind"] == "fact"));
    assert!(mems.iter().any(|n| n["memory_kind"] == "episode"));
    let fact = mems
        .iter()
        .find(|n| n["memory_kind"] == "fact")
        .expect("the fact must be a node");
    let episode = mems
        .iter()
        .find(|n| n["memory_kind"] == "episode")
        .expect("the episode must be a node");
    assert!(
        fact["memory_id"]
            .as_str()
            .is_some_and(|s| s.len() == 12 && s.chars().all(|c| c.is_ascii_hexdigit())),
        "a fact's memory id is its content hash, not its doc id: {v}"
    );
    assert_eq!(
        episode["memory_id"], "sess-alpha",
        "an episode's memory id is its session stem, not its doc id: {v}"
    );
    assert!(
        mems.iter().all(|n| n["memory_id"] != n["id"]),
        "memory_id is the id the reach endpoint takes and must not be the doc id: {v}"
    );
    assert!(
        nodes
            .iter()
            .any(|n| n["source_type"] == "project" && n["title"] == "/Users/x/repo"),
        "a scoped memory gets a project cluster node: {v}"
    );

    let edges = v["edges"].as_array().unwrap();
    let want_session =
        rhebok::shared::domain::model::Document::new_id("claude-session:///tmp/sess-alpha.jsonl");
    assert!(
        edges
            .iter()
            .any(|e| e["kind"] == "distilled-from" && e["to"] == want_session),
        "the episode must link to its session's node id: {v}"
    );
    assert!(
        edges
            .iter()
            .any(|e| e["kind"] == "scoped-to" && e["to"] == "project:/Users/x/repo"),
        "a scoped memory links to its project: {v}"
    );
    assert!(
        !edges.iter().any(|e| e["kind"] == "scoped-to"
            && e["from"] == mems.iter().find(|n| n["memory_kind"] == "episode").unwrap()["id"]),
        "a global memory has no project edge: {v}"
    );
}

#[test]
fn memory_reach_reports_what_one_memory_pulls_in() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let root = root_of_shared_db().join("memory");
    let _cleanup = RemoveOnDrop(root.clone());
    let cfg = rhebok::shared::domain::config::Config::load();
    let out = crate::common::memory::remember_at(
        &root,
        &cfg,
        Box::new(rhebok::contexts::embedding::OllamaEmbedder::new(&cfg.embed)),
        crate::common::memory::Remember {
            kind: rhebok::contexts::memory::MemoryKind::Fact,
            text: "PgBouncer runs in transaction mode in this deployment.".into(),
            title: None,
            project: None,
            confidence: 100,
            origin: rhebok::contexts::memory::Origin::User,
            session: None,
            source_hash: None,
            source_stamp: None,
            created: None,
        },
    )
    .unwrap();
    let rhebok::contexts::memory::Outcome::Saved { id } = out else {
        panic!("{out:?}")
    };

    let (status, body) = get(addr, &format!("/api/memory/reach?id={id}"));
    assert_eq!(status, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(v["reach"].is_array(), "{v}");
    assert!(
        !v["reach"].as_array().unwrap().is_empty(),
        "the memory must actually reach the corpus, or every assertion below is vacuous: {v}"
    );
    assert!(
        v["reach"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["uri"] != "" && r["relevance"].is_number()),
        "each reached document names itself and its relevance: {v}"
    );
    assert!(
        v["reach"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| !r["uri"].as_str().unwrap_or("").starts_with("memory://")),
        "a memory's reach is what it pulls from the corpus, not itself: {v}"
    );

    let (status, body) = get(addr, "/api/memory/reach?id=000000000000");
    assert_eq!(
        status, 200,
        "an unknown id is an answer, not a server failure"
    );
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(
        v["error"].as_str().unwrap_or("").contains("no memory"),
        "{v}"
    );
}

#[test]
fn a_post_body_is_read_and_an_oversized_one_is_refused() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let (status, body) = post_body(addr, "/api/memory/delete", None, r#"{"id":"000000000000"}"#);
    assert_eq!(status, 404, "the body was read and the id resolved: {body}");
    assert!(body.contains("no memory"), "{body}");

    let huge = format!(r#"{{"id":"{}"}}"#, "x".repeat(70 * 1024));
    let (status, body) = post_body(addr, "/api/memory/delete", None, &huge);
    assert_eq!(
        status, 413,
        "an oversized body is refused, not buffered: {body}"
    );
}

#[test]
fn saving_a_memory_from_the_dashboard_creates_then_edits_it() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let root = root_of_shared_db().join("memory");
    let _cleanup = RemoveOnDrop(root.clone());

    let (status, body) = post_body(
        addr,
        "/api/memory/save",
        None,
        r#"{"kind":"lesson","text":"Never comment code unless asked.","scope":"global","confidence":100}"#,
    );
    assert_eq!(status, 200, "{body}");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    let id = v["id"].as_str().expect("a save returns the id").to_string();

    let (status, body) = post_body(
        addr,
        "/api/memory/save",
        None,
        &format!(
            r#"{{"id":"{id}","kind":"lesson","text":"Never comment code unless the user asks.","scope":"global","confidence":90}}"#
        ),
    );
    assert_eq!(status, 200, "{body}");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    let new_id = v["id"].as_str().unwrap().to_string();
    assert_ne!(
        new_id, id,
        "editing the text changes the content-addressed id"
    );

    let (_, body) = get(addr, "/api/memories");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    let mems = v["memories"].as_array().unwrap();
    assert_eq!(mems.len(), 1, "an edit replaces rather than adding: {v}");
    assert!(mems[0]["text"].as_str().unwrap().contains("the user asks"));
    assert_eq!(mems[0]["facts"]["confidence"], 90);
    assert_eq!(
        mems[0]["facts"]["origin"], "user",
        "a memory written from the dashboard is the person's, not Claude's: {v}"
    );
    assert!(
        mems[0]["facts"]["project"].is_null(),
        "scope `global` means no project: {v}"
    );

    let (status, body) = post_body(
        addr,
        "/api/memory/save",
        None,
        r#"{"kind":"fact","text":"The staging database lives in eu-west-1.","scope":"/Users/x/repo","confidence":80}"#,
    );
    assert_eq!(status, 200, "{body}");
    let (_, body) = get(addr, "/api/memories");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    let scoped = v["memories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["facts"]["kind"] == "fact")
        .expect("the scoped fact must be saved");
    assert_eq!(
        scoped["facts"]["project"], "/Users/x/repo",
        "a scope that is not `global` becomes the project: {v}"
    );
    let scoped_id = scoped["id"].as_str().unwrap().to_string();
    let (status, body) = post_body(
        addr,
        "/api/memory/delete",
        None,
        &format!(r#"{{"id":"{scoped_id}"}}"#),
    );
    assert_eq!(status, 200, "{body}");

    let (status, body) = post_body(
        addr,
        "/api/memory/delete",
        None,
        &format!(r#"{{"id":"{new_id}"}}"#),
    );
    assert_eq!(status, 200, "{body}");
    let (_, body) = get(addr, "/api/memories");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(
        v["unavailable"].is_null(),
        "an unreadable pack reports an empty list too, so the emptiness below proves nothing without this: {v}"
    );
    assert!(v["memories"].as_array().unwrap().is_empty(), "{v}");
}

#[test]
fn memory_writes_refuse_a_foreign_origin_and_bad_input() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let root = root_of_shared_db().join("memory");
    let _cleanup = RemoveOnDrop(root.clone());

    let (status, body) = post_body(
        addr,
        "/api/memory/save",
        Some("http://evil.example"),
        r#"{"kind":"lesson","text":"Never comment code unless asked.","scope":"global","confidence":100}"#,
    );
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("origin"), "{body}");

    let (status, body) = post_body(
        addr,
        "/api/memory/save",
        None,
        r#"{"kind":"wish","text":"Never comment code unless asked.","scope":"global","confidence":100}"#,
    );
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("kind"), "{body}");

    let (status, body) = post_body(
        addr,
        "/api/memory/save",
        None,
        r#"{"kind":"lesson","text":"short","scope":"global","confidence":100}"#,
    );
    assert_eq!(
        status, 400,
        "a memory outside the length bounds is refused: {body}"
    );

    let (status, body) = post_body(addr, "/api/memory/save", None, "not json at all");
    assert_eq!(status, 400, "{body}");

    let (status, body) = post_body(
        addr,
        "/api/memory/save",
        None,
        r#"{"id":"000000000000","kind":"lesson","text":"Never comment code unless asked.","scope":"global","confidence":100}"#,
    );
    assert_eq!(
        status, 404,
        "a save naming an id edits that id and refuses when it does not exist, rather than creating: {body}"
    );
    assert!(body.contains("no memory"), "{body}");

    let (status, body) = post_body(addr, "/api/memory/delete", None, r#"{"id":"000000000000"}"#);
    assert_eq!(status, 404, "{body}");

    let (status, body) = post_body(addr, "/api/memory/delete", None, r#"{"id":""}"#);
    assert_eq!(
        status, 400,
        "an empty id prefix-matches every memory, so it must be refused rather than resolved: {body}"
    );

    let (status, body) = post_body(
        addr,
        "/api/memory/save",
        None,
        r#"{"kind":"lesson","text":"Never comment code unless asked.","scope":"global","confidence":101}"#,
    );
    assert_eq!(
        status, 400,
        "a confidence over 100 is refused, not clamped: {body}"
    );

    let (_, body) = get(addr, "/api/memories");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(
        v["unavailable"].is_null(),
        "an unreadable pack reports an empty list too, so the emptiness below proves nothing without this: {v}"
    );
    assert!(
        v["memories"].as_array().unwrap().is_empty(),
        "every refusal above must have written nothing: {v}"
    );
}

#[test]
fn a_write_is_refused_while_the_memory_store_is_locked() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let root = root_of_shared_db().join("memory");
    let _cleanup = RemoveOnDrop(root.clone());
    std::fs::create_dir_all(&root).unwrap();
    let lock = root.join("db.lock");
    std::fs::write(&lock, std::process::id().to_string()).unwrap();

    let (status, body) = post_body(
        addr,
        "/api/memory/save",
        None,
        r#"{"kind":"lesson","text":"Never comment code unless asked.","scope":"global","confidence":100}"#,
    );
    assert_eq!(
        status, 409,
        "a locked memory store refuses the write: {body}"
    );
    assert!(body.contains("busy"), "{body}");

    let (status, body) = post_body(addr, "/api/memory/delete", None, r#"{"id":"abc123"}"#);
    assert_eq!(status, 409, "{body}");

    std::fs::remove_file(&lock).unwrap();
    let (_, body) = get(addr, "/api/memories");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(
        v["unavailable"].is_null(),
        "an unreadable pack reports an empty list too: {v}"
    );
    assert!(
        v["memories"].as_array().unwrap().is_empty(),
        "a refused write wrote nothing: {v}"
    );
}

#[test]
fn a_body_that_arrives_after_the_headers_is_still_read() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let body = r#"{"id":"000000000000"}"#;
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(
        s,
        "POST /api/memory/delete HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .unwrap();
    s.flush().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(50));
    let _ = write!(s, "{body}");
    let _ = s.flush();
    let mut buf = String::new();
    let _ = s.read_to_string(&mut buf);
    let status: u16 = buf
        .split_whitespace()
        .nth(1)
        .unwrap_or("0")
        .parse()
        .unwrap_or(0);
    let out = buf.split("\r\n\r\n").nth(1).unwrap_or("");
    assert_eq!(
        status, 404,
        "the server must wait for a body that does not arrive with the headers: {out}"
    );
    assert!(out.contains("no memory"), "{out}");
}

fn shared_config() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("RHEBOK_CONFIG").unwrap())
}

struct RestoreConfig {
    path: std::path::PathBuf,
    original: Vec<u8>,
}

impl RestoreConfig {
    fn take() -> RestoreConfig {
        let path = shared_config();
        let original = std::fs::read(&path).unwrap();
        RestoreConfig { path, original }
    }
}

impl Drop for RestoreConfig {
    fn drop(&mut self) {
        std::fs::write(&self.path, &self.original).unwrap();
        let _ = std::fs::remove_file(rhebok::shared::infrastructure::env_file::env_path(
            &self.path,
        ));
    }
}

fn own_origin(addr: std::net::SocketAddr) -> String {
    format!("http://127.0.0.1:{}", addr.port())
}

fn json(body: &str) -> serde_json::Value {
    serde_json::from_str(body).unwrap_or_else(|e| panic!("{e}: {body}"))
}

fn current_etag(addr: std::net::SocketAddr) -> String {
    let (status, body) = get(addr, "/api/config");
    assert_eq!(status, 200, "{body}");
    json(&body)["etag"].as_str().unwrap().to_string()
}

fn write_private(path: &std::path::Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

#[cfg(unix)]
#[test]
fn an_update_child_that_crashes_is_reaped_and_the_next_update_is_accepted() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let paths = rhebok::shared::infrastructure::install_paths::Paths::at(
        dir.path(),
        Vec::new(),
        dir.path().join("claude"),
    );
    let cli = dir.path().join("crashing-rhebok");
    let script = format!(
        "#!/bin/sh\nprintf '{{\"pid\":%s,\"started_at\":0,\"from\":\"0.1.0\",\"to\":\"0.2.0\",\"phase\":\"downloading\",\"message\":\"\",\"done\":false,\"ok\":null}}' \"$$\" > '{}'\nexit 3\n",
        paths.update_status.display()
    );
    std::fs::write(&cli, script).unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();

    rhebok::contexts::installation::update_runs::start(&paths, &cli)
        .expect("the first update starts");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !paths.update_status.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "the update child never wrote its status"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let settled = loop {
        let status = rhebok::contexts::installation::update_runs::status_now(&paths);
        if let Some(status) = status.filter(|s| s.done) {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the crashed update never read as finished"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(settled.ok, Some(false), "{settled:?}");
    assert_eq!(settled.phase, "failed", "{settled:?}");
    assert_eq!(
        settled.message, "the update process ended with exit code 3 before it finished",
        "{settled:?}"
    );
    loop {
        match rhebok::contexts::installation::update_runs::start(&paths, &cli) {
            Ok(_) => break,
            Err(why) => assert!(
                std::time::Instant::now() < deadline,
                "the crashed update still refuses the next one: {why:?}"
            ),
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[cfg(unix)]
fn update_cli(dir: &std::path::Path, name: &str, body: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let cli = dir.join(name);
    std::fs::write(&cli, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    cli
}

#[cfg(unix)]
#[test]
fn a_second_update_is_refused_while_the_first_child_has_not_reported_yet() {
    let dir = tempfile::tempdir().unwrap();
    let paths = rhebok::shared::infrastructure::install_paths::Paths::at(
        dir.path(),
        Vec::new(),
        dir.path().join("claude"),
    );
    let cli = update_cli(dir.path(), "slow-rhebok", "sleep 3");

    let first = rhebok::contexts::installation::update_runs::start(&paths, &cli)
        .expect("the first update starts");
    let status = rhebok::contexts::installation::update_runs::status_now(&paths)
        .expect("a spawned update reads as running before it writes its status");
    assert_eq!(status.pid, first.pid, "{status:?}");
    assert!(!status.done, "{status:?}");
    assert_eq!(status.phase, "starting", "{status:?}");
    match rhebok::contexts::installation::update_runs::start(&paths, &cli) {
        Err(rhebok::shared::domain::dashboard_error::DashboardError::Conflict(why)) => {
            assert!(why.contains("already running"), "{why}")
        }
        other => panic!("a second update started beside the first: {other:?}"),
    }
}

#[cfg(unix)]
#[test]
fn an_update_child_that_fails_before_it_reports_is_reported_as_failed() {
    let dir = tempfile::tempdir().unwrap();
    let paths = rhebok::shared::infrastructure::install_paths::Paths::at(
        dir.path(),
        Vec::new(),
        dir.path().join("claude"),
    );
    let cli = update_cli(dir.path(), "refusing-rhebok", "exit 4");

    let started = rhebok::contexts::installation::update_runs::start(&paths, &cli)
        .expect("the update starts");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let failed = loop {
        let status = rhebok::contexts::installation::update_runs::status_now(&paths);
        if let Some(status) = status.filter(|s| s.done) {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "an update that exited 4 before it wrote its status was never reported"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(failed.pid, started.pid, "{failed:?}");
    assert_eq!(failed.ok, Some(false), "{failed:?}");
    assert_eq!(failed.phase, "failed", "{failed:?}");
    assert_eq!(
        failed.message, "the update process ended with exit code 4 before it reported any progress",
        "{failed:?}"
    );

    std::fs::write(
        &paths.update_status,
        serde_json::json!({ "pid": 9_999_999, "started_at": rhebok::contexts::installation::update::now() + 5, "from": "0.1.0", "to": "0.2.0", "phase": "done", "message": "updated", "done": true, "ok": true }).to_string(),
    )
    .unwrap();
    let later = rhebok::contexts::installation::update_runs::status_now(&paths).unwrap();
    assert_eq!(
        (later.pid, later.ok),
        (9_999_999, Some(true)),
        "an update that ran after the failed one is the one to report: {later:?}"
    );
}

#[test]
fn the_config_view_shows_file_effective_and_defaults_and_never_a_secret() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let restore = RestoreConfig::take();
    let mut text = String::from_utf8(restore.original.clone()).unwrap();
    text.push_str("token = \"sk-config-sentinel\"\n\n[backup.s3]\nbucket = \"b\"\nregion = \"r\"\naws_secret_access_key = \"sk-aws-sentinel\"\n");
    std::fs::write(&restore.path, &text).unwrap();
    write_private(
        &rhebok::shared::infrastructure::env_file::env_path(&restore.path),
        "RHEBOK_EMBED_URL=http://127.0.0.1:1\nRHEBOK_EMBED_MODEL=wire-model\nRHEBOK_EMBED_TOKEN=sk-env-sentinel\n",
    );

    let (status, body) = get(addr, "/api/config");
    assert_eq!(status, 200, "{body}");
    assert!(
        !body.contains("sentinel"),
        "a secret leaked into the GET body: {body}"
    );
    let v = json(&body);
    assert_eq!(v["path"], restore.path.display().to_string());
    assert_eq!(v["exists"], true);
    assert_eq!(
        v["etag"],
        rhebok::contexts::settings::edit::etag_of(Some(&text))
    );
    assert_eq!(v["secrets"]["embed.token"], "set");
    assert_eq!(v["endpoint"]["backend"], "remote");
    assert_eq!(v["endpoint"]["url"], "http://127.0.0.1:1");
    assert_eq!(v["endpoint"]["model"], "wire-model");
    assert!(v["file"]["embed"]["ollama_url"].is_string(), "{v}");
    assert!(v["file"]["hook"].is_null(), "only what the file sets: {v}");
    assert_eq!(v["effective"]["hook"]["threshold"], 0.66);
    assert_eq!(v["defaults"]["mcp"]["threshold"], 0.55);
    assert_eq!(v["env_overrides"], serde_json::json!([]));
    let errors: Vec<&str> = v["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        errors,
        ["embed.token", "backup.s3.aws_secret_access_key"],
        "{v}"
    );
}

#[test]
fn the_config_view_shows_the_weights_each_surface_retrieves_with() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let restore = RestoreConfig::take();
    let original = String::from_utf8(restore.original.clone()).unwrap();
    let transcript_weights = |extra: &str| {
        std::fs::write(&restore.path, format!("{original}{extra}")).unwrap();
        let (status, body) = get(addr, "/api/config");
        assert_eq!(status, 200, "{body}");
        let v = json(&body);
        (
            v["surface_weights"]["hook"]["transcript"].as_f64(),
            v["surface_weights"]["mcp"]["transcript"].as_f64(),
            v,
        )
    };

    let (hook, mcp, v) = transcript_weights("");
    assert_eq!((hook, mcp), (Some(0.45), Some(0.85)), "{v}");
    assert!(
        v["effective"]["mcp"]["weights"]["transcript"].is_null(),
        "{v}"
    );
    assert_eq!(v["surface_weights"]["mcp"]["markdown"], 1.0, "{v}");

    let (hook, mcp, v) = transcript_weights("\n[weights]\ntranscript = 0.4\n");
    assert_eq!((hook, mcp), (Some(0.4), Some(0.4)), "{v}");

    let (hook, mcp, v) = transcript_weights("\n[mcp.weights]\ntranscript = 0.6\n");
    assert_eq!((hook, mcp), (Some(0.45), Some(0.6)), "{v}");
}

#[test]
fn saving_the_config_checks_the_etag_and_the_values_and_keeps_a_backup() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let restore = RestoreConfig::take();
    let origin = own_origin(addr);
    let etag = current_etag(addr);

    let save = serde_json::json!({ "etag": etag, "set": { "hook.threshold": 0.7 } }).to_string();
    let (status, body) = post_body(addr, "/api/config", Some(&origin), &save);
    assert_eq!(status, 200, "{body}");
    let written = std::fs::read_to_string(&restore.path).unwrap();
    assert!(written.contains("[hook]\nthreshold = 0.7\n"), "{written}");
    assert!(
        written.contains("ollama_url"),
        "the rest of the file survives: {written}"
    );
    assert_eq!(
        json(&body)["etag"],
        rhebok::contexts::settings::edit::etag_of(Some(&written))
    );
    assert_eq!(json(&body)["effective"]["hook"]["threshold"], 0.7);
    assert_eq!(
        std::fs::read(rhebok::contexts::settings::edit::backup_path(&restore.path)).unwrap(),
        restore.original
    );

    let (status, body) = post_body(addr, "/api/config", Some(&origin), &save);
    assert_eq!(status, 409, "a stale etag must not overwrite: {body}");
    assert_eq!(
        json(&body)["etag"],
        rhebok::contexts::settings::edit::etag_of(Some(&written))
    );
    assert_eq!(std::fs::read_to_string(&restore.path).unwrap(), written);

    let fresh = rhebok::contexts::settings::edit::etag_of(Some(&written));
    let bad = serde_json::json!({ "etag": fresh, "set": { "hook.quality": 9 } }).to_string();
    let (status, body) = post_body(addr, "/api/config", Some(&origin), &bad);
    assert_eq!(status, 422, "{body}");
    assert_eq!(json(&body)["errors"][0]["path"], "hook.quality");
    assert_eq!(std::fs::read_to_string(&restore.path).unwrap(), written);

    let reset = serde_json::json!({ "etag": fresh, "unset": ["hook.threshold"] }).to_string();
    let (status, body) = post_body(addr, "/api/config", Some(&origin), &reset);
    assert_eq!(status, 200, "{body}");
    assert_eq!(json(&body)["effective"]["hook"]["threshold"], 0.66);
}

#[test]
fn config_writes_refuse_a_foreign_origin() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let restore = RestoreConfig::take();
    let etag = rhebok::contexts::settings::edit::etag_of(Some(
        std::str::from_utf8(&restore.original).unwrap(),
    ));
    let save = serde_json::json!({ "etag": etag, "set": { "hook.threshold": 0.7 } }).to_string();
    for path in [
        "/api/config",
        "/api/config/check",
        "/api/config/embed",
        "/api/index",
        "/api/embed/test",
    ] {
        let (status, body) = post_body(addr, path, Some("http://evil.example"), &save);
        assert_eq!(status, 409, "{path}: {body}");
        assert!(body.contains("origin"), "{path}: {body}");
    }
    assert_eq!(std::fs::read(&restore.path).unwrap(), restore.original);
    assert!(!rhebok::shared::infrastructure::env_file::env_path(&restore.path).exists());
}

#[test]
fn checking_a_change_reports_its_errors_and_writes_nothing() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let restore = RestoreConfig::take();
    let before = std::fs::metadata(&restore.path)
        .unwrap()
        .modified()
        .unwrap();
    let body =
        serde_json::json!({ "set": { "hook.thresold": 0.5, "mcp.threshold": 2 } }).to_string();
    let (status, out) = post_body(addr, "/api/config/check", Some(&own_origin(addr)), &body);
    assert_eq!(status, 200, "{out}");
    let v = json(&out);
    let paths: Vec<&str> = v["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["hook.thresold", "mcp.threshold"], "{v}");
    assert!(v["errors"][0]["message"]
        .as_str()
        .unwrap()
        .contains("did you mean `threshold`"));
    assert_eq!(v["blocking"], v["errors"]);
    assert_eq!(std::fs::read(&restore.path).unwrap(), restore.original);
    assert_eq!(
        std::fs::metadata(&restore.path)
            .unwrap()
            .modified()
            .unwrap(),
        before
    );
}

#[test]
fn testing_the_embedder_reports_an_unreachable_endpoint_without_failing() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let restore = RestoreConfig::take();
    let (status, body) = post_body(addr, "/api/embed/test", None, "{}");
    assert_eq!(status, 200, "{body}");
    let v = json(&body);
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["backend"], "ollama");
    assert_eq!(v["dimensions"], 512);

    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dead = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    std::fs::write(&restore.path, format!("[embed]\nollama_url = \"{dead}\"\n")).unwrap();
    let (status, body) = post_body(addr, "/api/embed/test", None, "");
    assert_eq!(
        status, 200,
        "an unreachable endpoint is an answer, not an outage: {body}"
    );
    let v = json(&body);
    assert_eq!(v["ok"], false, "{v}");
    assert_eq!(v["url"], dead);
    assert!(
        v["error"]
            .as_str()
            .is_some_and(|e| e.contains("Ollama is not running at")),
        "{v}"
    );
    assert!(v["dimensions"].is_null(), "{v}");
}

#[test]
fn the_embedding_endpoint_is_written_to_the_env_file_and_its_token_is_write_only() {
    use std::os::unix::fs::PermissionsExt;
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let restore = RestoreConfig::take();
    let env = rhebok::shared::infrastructure::env_file::env_path(&restore.path);
    let origin = own_origin(addr);

    let body = r#"{"url":"http://127.0.0.1:1/","model":"wire","token":"sk-write-only-sentinel"}"#;
    let (status, out) = post_body(addr, "/api/config/embed", Some(&origin), body);
    assert_eq!(status, 200, "{out}");
    assert!(!out.contains("sentinel"), "{out}");
    let v = json(&out);
    assert_eq!(v["secrets"]["embed.token"], "set");
    assert_eq!(v["endpoint"]["backend"], "remote");
    assert!(v["endpoint"]["error"].is_null(), "{v}");
    assert_eq!(
        std::fs::metadata(&env).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(std::fs::read_to_string(&env)
        .unwrap()
        .contains("RHEBOK_EMBED_TOKEN=sk-write-only-sentinel"));
    let (_, got) = get(addr, "/api/config");
    assert!(!got.contains("sentinel"), "{got}");

    let (status, out) = post_body(
        addr,
        "/api/config/embed",
        Some(&origin),
        r#"{"model":null}"#,
    );
    assert_eq!(
        status, 422,
        "a URL without a model would break every embed: {out}"
    );
    assert_eq!(json(&out)["errors"][0]["path"], "endpoint.model");
    let (status, out) = post_body(
        addr,
        "/api/config/embed",
        Some(&origin),
        r#"{"url":"ftp://x"}"#,
    );
    assert_eq!(status, 422, "{out}");

    let (status, out) = post_body(
        addr,
        "/api/config/embed",
        Some(&origin),
        r#"{"model":"other"}"#,
    );
    assert_eq!(status, 200, "{out}");
    assert!(
        std::fs::read_to_string(&env)
            .unwrap()
            .contains("RHEBOK_EMBED_TOKEN=sk-write-only-sentinel"),
        "an absent token is left alone"
    );

    let (status, out) = post_body(
        addr,
        "/api/config/embed",
        Some(&origin),
        r#"{"url":null,"model":null,"token":null}"#,
    );
    assert_eq!(status, 200, "{out}");
    let v = json(&out);
    assert_eq!(v["secrets"]["embed.token"], "unset");
    assert_eq!(v["endpoint"]["backend"], "ollama");
    assert_eq!(std::fs::read_to_string(&env).unwrap(), "");
}

#[test]
fn starting_an_index_is_refused_while_one_runs() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let lock = std::path::PathBuf::from(std::env::var("RHEBOK_DB").unwrap()).with_extension("lock");
    std::fs::write(&lock, std::process::id().to_string()).unwrap();
    let (status, body) = post(addr, "/api/index", None);
    std::fs::remove_file(&lock).unwrap();
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("already running"), "{body}");
}

#[test]
fn a_saved_config_change_reaches_the_read_routes_without_a_restart() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let _restore = RestoreConfig::take();
    let search = "/api/search?q=pgbouncer%20transaction";
    let (_, before) = get(addr, search);
    let threshold = |body: &str| json(body)["threshold"].as_f64().unwrap();
    assert!((threshold(&before) - 0.66).abs() < 1e-6, "{before}");

    let save = serde_json::json!({
        "etag": current_etag(addr),
        "set": { "hook.threshold": 0.25, "memory.enabled": false },
    })
    .to_string();
    let (status, body) = post_body(addr, "/api/config", Some(&own_origin(addr)), &save);
    assert_eq!(status, 200, "{body}");

    let (status, after) = get(addr, search);
    assert_eq!(status, 200, "{after}");
    assert!((threshold(&after) - 0.25).abs() < 1e-6, "{after}");
    let (_, memories) = get(addr, "/api/memories");
    assert!(
        json(&memories)["unavailable"].is_string(),
        "memory.enabled = false must reach /api/memories: {memories}"
    );
}

#[test]
fn the_index_run_status_is_empty_before_any_run() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let (status, body) = get(addr, "/api/index");
    assert_eq!(status, 200, "{body}");
    assert!(json(&body)["run"].is_null(), "{body}");
}

fn agent_env(dir: &std::path::Path) -> rhebok::contexts::agents::AgentEnv {
    let home = dir.join("home");
    let paths = rhebok::shared::infrastructure::install_paths::Paths::at(
        &home.join("rhebok"),
        vec![],
        home.join("cache"),
    );
    rhebok::contexts::agents::AgentEnv::at(&home, paths, vec![])
}

#[test]
fn the_agents_api_lists_connects_and_disconnects_behind_the_origin_check() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let env = agent_env(&root_of_shared_db());
    let cursor = env.home.join(".cursor/mcp.json");

    let (status, body) = get(addr, "/api/agents");
    assert_eq!(status, 200, "{body}");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    let agents = v["agents"].as_array().unwrap();
    assert_eq!(agents.len(), 6, "{v}");
    assert!(agents.iter().any(|a| a["id"] == "hermes"), "{v}");
    assert!(v["snippets"]["mcp_json"]
        .as_str()
        .unwrap()
        .contains("\"mcp\""));

    let body = r#"{"id":"cursor"}"#;
    let (status, out) = post_body(
        addr,
        "/api/agents/connect",
        Some("http://evil.example"),
        body,
    );
    assert_eq!(status, 409, "{out}");
    assert!(!cursor.exists(), "a refused origin writes nothing");

    let origin = format!("http://127.0.0.1:{}", addr.port());
    let (status, out) = post_body(addr, "/api/agents/connect", Some(&origin), body);
    assert_eq!(status, 200, "{out}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["agent"]["id"], "cursor");
    assert_eq!(v["change"]["files"][0], cursor.display().to_string());
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&cursor).unwrap()).unwrap();
    assert_eq!(written["mcpServers"]["rhebok"]["args"][0], "mcp");

    let (status, out) = post_body(addr, "/api/agents/disconnect", Some(&origin), body);
    assert_eq!(status, 200, "{out}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["agent"]["status"]["state"], "not_connected");

    let (status, _) = post_body(
        addr,
        "/api/agents/connect",
        Some(&origin),
        r#"{"id":"vim"}"#,
    );
    assert_eq!(status, 404);
    let (status, _) = post_body(addr, "/api/agents/connect", Some(&origin), "nope");
    assert_eq!(status, 400);
}

fn check<'a>(v: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no `{name}` check: {v}"))
}

#[test]
fn the_install_view_names_each_failed_check_with_its_fix_and_the_config_errors() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let restore = RestoreConfig::take();
    let env = agent_env(&root_of_shared_db());
    let exe = std::env::current_exe().unwrap();

    let (status, body) = get(addr, "/api/install");
    assert_eq!(status, 200, "{body}");
    let v = json(&body);
    assert_eq!(v["binary"], env.bin().display().to_string(), "{v}");
    let binary = check(&v, "binary");
    assert_eq!(binary["ok"], false, "{v}");
    assert!(
        binary["detail"]
            .as_str()
            .unwrap()
            .contains(&env.bin().display().to_string()),
        "{v}"
    );
    assert_eq!(binary["fix"]["kind"], "command", "{v}");
    assert_eq!(
        binary["fix"]["command"],
        format!("\"{}\" install", exe.display()),
        "{v}"
    );
    let plugin = check(&v, "plugin");
    assert_eq!(plugin["ok"], false, "{v}");
    assert_eq!(
        plugin["fix"]["kind"], "command",
        "with no `claude` to connect through, only an install writes the plugin: {v}"
    );
    let claude = check(&v, "claude");
    assert_eq!(claude["ok"], false, "{v}");
    assert_eq!(claude["fix"]["kind"], "manual", "{v}");
    assert!(check(&v, "path")["fix"].is_object(), "{v}");
    assert_eq!(v["config"]["path"], restore.path.display().to_string());
    assert_eq!(v["config"]["errors"], serde_json::json!([]), "{v}");
    assert_eq!(v["embed"]["backend"], "ollama", "{v}");
    assert!(
        v["embed"]["url"]
            .as_str()
            .is_some_and(|u| u.starts_with("http://127.0.0.1")),
        "{v}"
    );

    std::fs::create_dir_all(env.bin().parent().unwrap()).unwrap();
    let _placed = RemoveOnDrop(env.bin().parent().unwrap().to_path_buf());
    std::os::unix::fs::symlink(&exe, env.bin()).unwrap();
    std::fs::write(
        &restore.path,
        format!(
            "hook.thresold = 0.5\n{}",
            String::from_utf8_lossy(&restore.original)
        ),
    )
    .unwrap();
    let (status, body) = get(addr, "/api/install");
    assert_eq!(status, 200, "{body}");
    let v = json(&body);
    let binary = check(&v, "binary");
    assert_eq!(binary["ok"], true, "{v}");
    assert!(
        binary["fix"].is_null(),
        "a passing check offers no fix: {v}"
    );
    let errors = v["config"]["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1, "{v}");
    assert_eq!(errors[0]["path"], "hook.thresold", "{v}");
}

#[test]
fn a_machine_that_never_indexed_reads_as_empty_and_a_swap_window_still_as_busy() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let good_db = std::env::var("RHEBOK_DB").unwrap();
    let fresh = tempfile::tempdir().unwrap();
    let db = fresh.path().join("db");
    unsafe { std::env::set_var("RHEBOK_DB", &db) };
    let stats = get(addr, "/api/stats");
    let graph = get(addr, "/api/graph");
    std::fs::create_dir_all(db.with_extension("old")).unwrap();
    let swapping = get(addr, "/api/stats");
    unsafe { std::env::set_var("RHEBOK_DB", &good_db) };

    assert_eq!(stats.0, 200, "{}", stats.1);
    let v = json(&stats.1);
    assert_eq!(v["documents"], 0, "{v}");
    assert_eq!(v["chunks"], 0, "{v}");
    assert_eq!(graph.0, 200, "{}", graph.1);
    assert_eq!(json(&graph.1)["edges"], serde_json::json!([]));
    assert_eq!(
        swapping.0, 503,
        "a live index renamed aside mid-swap is busy, not empty: {}",
        swapping.1
    );
}

fn get_content_type(addr: std::net::SocketAddr, path: &str) -> (u16, Option<String>) {
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while s.read_exact(&mut byte).is_ok() {
        buf.push(byte[0]);
        if buf.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let header_part = String::from_utf8_lossy(&buf);
    let status: u16 = header_part
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let content_type = header_part
        .lines()
        .find_map(|line| line.strip_prefix("Content-Type: "))
        .map(|val| val.trim().to_string());
    (status, content_type)
}

fn built_asset_ending_with(suffix: &str) -> String {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("dashboard/dist/assets");
    let name = std::fs::read_dir(&assets)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(suffix))
        .min()
        .unwrap_or_else(|| panic!("no {suffix} file in {}", assets.display()));
    format!("/assets/{name}")
}

#[test]
fn static_assets_serve_accurate_content_types() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());

    let (status, ctype) = get_content_type(addr, "/fonts/IBM-Plex-sans-OFL.txt");
    assert_eq!(status, 200);
    assert_eq!(ctype.as_deref(), Some("text/plain; charset=utf-8"));

    let (status, ctype) = get_content_type(addr, &built_asset_ending_with(".woff2"));
    assert_eq!(status, 200);
    assert_eq!(ctype.as_deref(), Some("font/woff2"));

    let (status, ctype) = get_content_type(addr, "/");
    assert_eq!(status, 200);
    assert_eq!(ctype.as_deref(), Some("text/html"));

    let (status, ctype) = get_content_type(addr, "/settings");
    assert_eq!(status, 200);
    assert_eq!(ctype.as_deref(), Some("text/html"));

    let (status, ctype) = get_content_type(addr, "/assets/no-such-bundle.js");
    assert_eq!(status, 200);
    assert_eq!(ctype.as_deref(), Some("text/html"));
}

fn get_with_host_line(addr: std::net::SocketAddr, path: &str, host_line: &str) -> (u16, String) {
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(
        s,
        "GET {path} HTTP/1.1\r\n{host_line}Connection: close\r\n\r\n"
    )
    .unwrap();
    let mut buf = String::new();
    s.read_to_string(&mut buf).unwrap();
    let status: u16 = buf.split_whitespace().nth(1).unwrap().parse().unwrap();
    let body = buf.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

#[test]
fn a_request_naming_another_host_is_refused_on_every_route_and_this_dashboards_names_are_served() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let port = addr.port();
    let foreign = [
        format!("Host: evil.example:{port}\r\n"),
        format!("Host: 127.0.0.1:{}\r\n", port.wrapping_add(1)),
        format!("Host: 127.0.0.1.evil.example:{port}\r\n"),
        "Host: 127.0.0.1\r\n".to_string(),
        format!("Host: {addr}\r\nHost: evil.example:{port}\r\n"),
        String::new(),
    ];
    for path in [
        "/api/memories",
        "/api/search?q=pooling",
        "/api/config",
        "/",
        "/settings",
    ] {
        for host_line in &foreign {
            let (status, body) = get_with_host_line(addr, path, host_line);
            assert_eq!(
                status, 421,
                "GET {path} with {host_line:?} must be refused before routing: {body}"
            );
            let v: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert!(
                v["error"].as_str().unwrap_or("").contains("Host"),
                "the refusal must say why: {v}"
            );
        }
    }
    for host in [
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        format!("LocalHost:{port}"),
        format!("[::1]:{port}"),
    ] {
        for path in ["/api/memories", "/"] {
            let (status, body) = get_with_host_line(addr, path, &format!("Host: {host}\r\n"));
            assert_eq!(
                status, 200,
                "GET {path} with Host {host} must be served: {body}"
            );
        }
    }
}

#[test]
fn a_post_naming_another_host_is_refused_without_waiting_for_its_body() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let port = addr.port();
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    write!(
        s,
        "POST /api/memory/delete HTTP/1.1\r\nHost: evil.example:{port}\r\nOrigin: http://127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: 100\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    s.flush().unwrap();
    let mut buf = String::new();
    let _ = s.read_to_string(&mut buf);
    assert!(
        buf.starts_with("HTTP/1.1 421 "),
        "a foreign Host must be answered at once, before the 100-byte body it promised: {buf:?}"
    );
}

fn scrub_machine(s: &str) -> String {
    let exe = std::env::current_exe().unwrap().display().to_string();
    let s = s.replace(&exe, "<exe>");
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(at) = rest.find("(os error ") {
        let cut = at + "(os error ".len();
        out.push_str(&rest[..cut]);
        let digits = rest[cut..].chars().take_while(char::is_ascii_digit).count();
        out.push_str("<n>");
        rest = &rest[cut + digits..];
    }
    out.push_str(rest);
    scrub_ports(&out)
}

fn scrub_ports(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(at) = rest.find("127.0.0.1:") {
        let cut = at + "127.0.0.1:".len();
        out.push_str(&rest[..cut]);
        let digits = rest[cut..].chars().take_while(char::is_ascii_digit).count();
        if digits > 0 {
            out.push_str("<port>");
        }
        rest = &rest[cut + digits..];
    }
    out.push_str(rest);
    out
}

fn normalise(v: serde_json::Value, root: &std::path::Path) -> serde_json::Value {
    use serde_json::Value;
    let root = root.display().to_string();
    let walk = |v: Value| normalise(v, std::path::Path::new(&root));
    match v {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| {
                    let volatile_number = v.is_number()
                        && (matches!(
                            k.as_str(),
                            "pid" | "latency_ms" | "elapsed_ms" | "mtime" | "concurrency"
                        ) || k.ends_with("_at")
                            || (k.ends_with("_secs") && k != "distill_idle_secs"));
                    let value = if volatile_number {
                        Value::String("<n>".into())
                    } else if k == "etag" && v.is_string() {
                        Value::String("<etag>".into())
                    } else {
                        walk(v)
                    };
                    (k, value)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(walk).collect()),
        Value::String(s) if s == env!("CARGO_PKG_VERSION") => Value::String("<version>".into()),
        Value::String(s) => {
            let s = if s.starts_with(&root) {
                format!("<root>{}", &s[root.len()..])
            } else {
                s.replace(&root, "<root>")
            };
            Value::String(scrub_machine(&s))
        }
        other => other,
    }
}

fn snapshot(name: &str, status: u16, body: &str) {
    let parsed: serde_json::Value = serde_json::from_str(body)
        .unwrap_or_else(|e| panic!("snapshot {name}: body is not JSON ({e}): {body}"));
    let root = root_of_shared_db();
    let actual = serde_json::json!({
        "status": status,
        "body": normalise(parsed, &root),
    });
    let mut text = serde_json::to_string_pretty(&actual).unwrap();
    text.push('\n');
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots/dashboard")
        .join(format!("{name}.json"));
    if std::env::var("RHEBOK_UPDATE_SNAPSHOTS").as_deref() == Ok("1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &text).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "missing snapshot {}; run with RHEBOK_UPDATE_SNAPSHOTS=1",
            path.display()
        )
    });
    assert_eq!(text, expected, "snapshot {name} changed");
}

fn snapshot_get(name: &str, path: &str) {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let (status, body) = get(addr, path);
    snapshot(name, status, &body);
}

fn snapshot_post(name: &str, path: &str, body: &str) {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let _cleanup = RemoveOnDrop(root_of_shared_db().join("memory"));
    let (status, out) = post_body(addr, path, Some(&own_origin(addr)), body);
    snapshot(name, status, &out);
}

fn a_lesson() -> &'static str {
    r#"{"kind":"lesson","text":"Never comment code unless asked.","scope":"global","confidence":100}"#
}

fn remembered_fact(root: &std::path::Path) -> String {
    let cfg = rhebok::shared::domain::config::Config::load();
    let out = crate::common::memory::remember_at(
        root,
        &cfg,
        Box::new(rhebok::contexts::embedding::OllamaEmbedder::new(&cfg.embed)),
        crate::common::memory::Remember {
            kind: rhebok::contexts::memory::MemoryKind::Fact,
            text: "PgBouncer runs in transaction mode in this deployment.".into(),
            title: None,
            project: None,
            confidence: 100,
            origin: rhebok::contexts::memory::Origin::User,
            session: None,
            source_hash: None,
            source_stamp: None,
            created: Some(1_767_225_600),
        },
    )
    .unwrap();
    let rhebok::contexts::memory::Outcome::Saved { id } = out else {
        panic!("{out:?}")
    };
    id
}

#[test]
fn snapshot_stats() {
    snapshot_get("stats", "/api/stats");
}

#[test]
fn snapshot_progress() {
    snapshot_get("progress", "/api/progress");
}

#[test]
fn snapshot_version() {
    snapshot_get("version", "/api/version");
}

#[test]
fn snapshot_graph() {
    snapshot_get("graph", "/api/graph");
}

#[test]
fn snapshot_document_found() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let (_, graph) = get(addr, "/api/graph");
    let id = json(&graph)["nodes"][0]["id"].as_str().unwrap().to_string();
    let (status, body) = get(addr, &format!("/api/document?id={id}"));
    snapshot("document.found", status, &body);
}

#[test]
fn snapshot_document_missing() {
    snapshot_get("document.missing", "/api/document?id=no-such-document");
}

#[test]
fn snapshot_search_hits() {
    snapshot_get(
        "search.hits",
        "/api/search?q=pgbouncer%20transaction&tier=1",
    );
}

#[test]
fn snapshot_search_embedder_unreachable() {
    server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let dead = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let mut cfg = rhebok::shared::domain::config::Config::load();
    cfg.embed.ollama_url = format!("http://{dead}");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || rhebok::interfaces::http::serve_on(cfg, listener));
    let (status, body) = get(addr, "/api/search?q=pgbouncer&tier=0");
    snapshot("search.embedder_unreachable", status, &body);
}

#[test]
fn snapshot_memories() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let root = root_of_shared_db().join("memory");
    let _cleanup = RemoveOnDrop(root.clone());
    let (status, body) = get(addr, "/api/memories");
    snapshot("memories.empty", status, &body);
    remembered_fact(&root);
    let (status, body) = get(addr, "/api/memories");
    snapshot("memories.one", status, &body);
}

#[test]
fn snapshot_memory_reach() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let root = root_of_shared_db().join("memory");
    let _cleanup = RemoveOnDrop(root.clone());
    let id = remembered_fact(&root);
    let (status, body) = get(addr, &format!("/api/memory/reach?id={id}"));
    snapshot("memory_reach.found", status, &body);
    let (status, body) = get(addr, "/api/memory/reach?id=000000000000");
    snapshot("memory_reach.unknown", status, &body);
}

#[test]
fn snapshot_ignore_preview() {
    snapshot_get(
        "ignore_preview",
        "/api/ignore/preview?pattern=workflows%2F*%2Fjournal.jsonl",
    );
}

#[test]
fn snapshot_config() {
    snapshot_get("config", "/api/config");
}

#[test]
fn snapshot_index_no_run() {
    snapshot_get("index.no_run", "/api/index");
}

#[test]
fn snapshot_install() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let (status, body) = get(addr, "/api/install");
    let mut v = json(&body);
    for c in v["checks"].as_array_mut().unwrap() {
        if matches!(c["name"].as_str(), Some("path" | "claude")) {
            for key in ["ok", "detail", "fix"] {
                if c.get(key).is_some() {
                    c[key] = serde_json::json!("<depends on this machine>");
                }
            }
        }
    }
    snapshot("install", status, &v.to_string());
}

#[test]
fn snapshot_agents() {
    snapshot_get("agents", "/api/agents");
}

#[test]
fn snapshot_unknown_api_path() {
    snapshot_get("unknown", "/api/x");
}

#[test]
fn snapshot_memory_save_created() {
    snapshot_post("memory_save.created", "/api/memory/save", a_lesson());
}

#[test]
fn snapshot_memory_save_duplicate() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let _cleanup = RemoveOnDrop(root_of_shared_db().join("memory"));
    let (first, body) = post_body(addr, "/api/memory/save", None, a_lesson());
    assert_eq!(first, 200, "{body}");
    let (status, body) = post_body(addr, "/api/memory/save", None, a_lesson());
    snapshot("memory_save.duplicate", status, &body);
}

#[test]
fn snapshot_memory_save_bad_kind() {
    snapshot_post(
        "memory_save.bad_kind",
        "/api/memory/save",
        r#"{"kind":"wish","text":"Never comment code unless asked.","scope":"global","confidence":100}"#,
    );
}

#[test]
fn snapshot_memory_save_confidence_101() {
    snapshot_post(
        "memory_save.confidence_101",
        "/api/memory/save",
        r#"{"kind":"lesson","text":"Never comment code unless asked.","scope":"global","confidence":101}"#,
    );
}

#[test]
fn snapshot_memory_delete_deleted() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let _cleanup = RemoveOnDrop(root_of_shared_db().join("memory"));
    let (status, body) = post_body(addr, "/api/memory/save", None, a_lesson());
    assert_eq!(status, 200, "{body}");
    let id = json(&body)["id"].as_str().unwrap().to_string();
    let (status, body) = post_body(
        addr,
        "/api/memory/delete",
        None,
        &format!(r#"{{"id":"{id}"}}"#),
    );
    snapshot("memory_delete.deleted", status, &body);
}

#[test]
fn snapshot_memory_delete_not_found() {
    snapshot_post(
        "memory_delete.not_found",
        "/api/memory/delete",
        r#"{"id":"000000000000"}"#,
    );
}

#[test]
fn snapshot_memory_delete_empty_id() {
    snapshot_post(
        "memory_delete.empty_id",
        "/api/memory/delete",
        r#"{"id":""}"#,
    );
}

#[test]
fn snapshot_config_saved_mismatched_and_invalid() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let _restore = RestoreConfig::take();
    let origin = own_origin(addr);
    let etag = current_etag(addr);
    let save = serde_json::json!({ "etag": etag, "set": { "hook.threshold": 0.7 } }).to_string();
    let (status, body) = post_body(addr, "/api/config", Some(&origin), &save);
    snapshot("config.saved", status, &body);
    let (status, body) = post_body(addr, "/api/config", Some(&origin), &save);
    snapshot("config.etag_mismatch", status, &body);
    let fresh = current_etag(addr);
    let bad = serde_json::json!({ "etag": fresh, "set": { "hook.quality": 9 } }).to_string();
    let (status, body) = post_body(addr, "/api/config", Some(&origin), &bad);
    snapshot("config.field_error", status, &body);
}

#[test]
fn snapshot_config_check() {
    snapshot_post(
        "config_check",
        "/api/config/check",
        r#"{"set":{"hook.thresold":0.5,"mcp.threshold":2}}"#,
    );
}

#[test]
fn snapshot_config_embed_bad_body() {
    snapshot_post("config_embed.bad_body", "/api/config/embed", "not json");
}

#[test]
fn snapshot_index_bad_body() {
    snapshot_post("index.bad_body", "/api/index", "not json");
}

#[test]
fn snapshot_embed_test_unreachable() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let restore = RestoreConfig::take();
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dead = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    std::fs::write(&restore.path, format!("[embed]\nollama_url = \"{dead}\"\n")).unwrap();
    let (status, body) = post_body(addr, "/api/embed/test", Some(&own_origin(addr)), "");
    snapshot("embed_test.unreachable", status, &body);
}

#[test]
fn snapshot_agents_connect_unknown_agent() {
    snapshot_post(
        "agents_connect.unknown_agent",
        "/api/agents/connect",
        r#"{"id":"vim"}"#,
    );
}

#[test]
fn stats_of_a_machine_that_never_indexed_is_zero_but_mid_swap_is_unavailable() {
    use rhebok::contexts::diagnostics::stats;
    use rhebok::shared::domain::dashboard_error::DashboardError;
    server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let good_db = std::env::var("RHEBOK_DB").unwrap();
    let cfg = rhebok::shared::domain::config::Config::load();
    let fresh = tempfile::tempdir().unwrap();
    let db = fresh.path().join("db");
    unsafe { std::env::set_var("RHEBOK_DB", &db) };
    let never_indexed = stats::stats(&cfg);
    let graph = rhebok::contexts::diagnostics::graph::graph(&cfg, 2);
    std::fs::create_dir_all(db.with_extension("old")).unwrap();
    let swapping = stats::stats(&cfg);
    unsafe { std::env::set_var("RHEBOK_DB", &good_db) };

    assert_eq!(never_indexed.unwrap().documents, 0);
    assert!(graph.unwrap().edges.is_empty());
    assert!(matches!(swapping, Err(DashboardError::Unavailable(_))));
}

#[test]
fn the_read_only_views_answer_from_the_shared_corpus() {
    use rhebok::contexts::corpus::index_runs as index;
    use rhebok::contexts::diagnostics::{graph, stats};
    use rhebok::contexts::installation::version;
    server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let cfg = rhebok::shared::domain::config::Config::load();

    let s = stats::stats(&cfg).unwrap();
    assert_eq!((s.documents, s.chunks), (1, 1));
    assert_eq!(s.tiers.hook, 1);

    assert!(matches!(
        index::progress().unwrap(),
        index::Progress::Idle { idle: true }
    ));

    let g = graph::graph(&cfg, 2).unwrap();
    assert_eq!(g.nodes.len(), 1);
    let id = g.nodes[0].id.clone();

    match rhebok::contexts::retrieval::show_document::show_document(&cfg, &id).unwrap() {
        rhebok::contexts::retrieval::show_document::Document::Found(d) => {
            assert_eq!(d.title, "Alpha")
        }
        other => panic!("expected the document, got {other:?}"),
    }
    match rhebok::contexts::retrieval::show_document::show_document(&cfg, "nope").unwrap() {
        rhebok::contexts::retrieval::show_document::Document::Missing { error } => {
            assert_eq!(error, "unknown document")
        }
        other => panic!("expected a missing document, got {other:?}"),
    }
    match rhebok::contexts::retrieval::show_document::show_document(&cfg, "  ").unwrap() {
        rhebok::contexts::retrieval::show_document::Document::Missing { error } => {
            assert_eq!(error, "missing id")
        }
        other => panic!("expected a missing id, got {other:?}"),
    }

    let v = version::version(false).unwrap();
    assert_eq!(v.installed, env!("CARGO_PKG_VERSION"));
}

#[test]
fn search_tells_a_refusal_from_an_outage() {
    use rhebok::contexts::retrieval::explain_search::{explain_search as search, SearchQuery};
    use rhebok::shared::domain::dashboard_error::DashboardError;
    server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let good_db = std::env::var("RHEBOK_DB").unwrap();
    let query = |q: &str, tier| SearchQuery {
        q: q.to_string(),
        tier,
    };

    let cfg = rhebok::shared::domain::config::Config::load();
    let found = search(&cfg, &query("pgbouncer transaction", Some(1))).unwrap();
    assert!(found.error.is_none());
    assert!(!found.explain.unwrap().fused.is_empty());
    assert_eq!(
        search(&cfg, &query("  ", None)).unwrap().error.as_deref(),
        Some("empty query")
    );

    let dead = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let mut unreachable = cfg.clone();
    unreachable.embed.ollama_url = format!("http://{dead}");
    let outcome = search(&unreachable, &query("pgbouncer", Some(0))).unwrap();
    assert_eq!(
        outcome.error.as_deref(),
        Some("embedding model unavailable")
    );

    let empty = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("RHEBOK_DB", empty.path()) };
    let unopenable = search(&cfg, &query("anything", None));
    unsafe { std::env::set_var("RHEBOK_DB", &good_db) };
    assert!(
        matches!(unopenable, Err(DashboardError::Unavailable(_))),
        "{unopenable:?}"
    );
}

#[test]
fn the_memory_reads_answer_without_an_error_path() {
    use rhebok::contexts::memory::view_memories as memories;
    server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let cfg = rhebok::shared::domain::config::Config::load();

    let none = memories::list(&cfg);
    assert!(none.memories.is_empty());
    assert!(none.unavailable.is_none());
    assert_eq!(
        rhebok::contexts::retrieval::reach_of_memory::reach_of_memory(&cfg, " ")
            .unwrap()
            .error
            .as_deref(),
        Some("no id given")
    );
    assert!(
        rhebok::contexts::retrieval::reach_of_memory::reach_of_memory(&cfg, "000000000000")
            .unwrap()
            .error
            .unwrap()
            .contains("no memory")
    );
}

#[test]
fn memory_reach_keeps_its_503_when_the_store_cannot_open() {
    use rhebok::shared::domain::dashboard_error::DashboardError;
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let empty = tempfile::tempdir().unwrap();
    let root = empty.path().join("memory");
    let cfg = rhebok::shared::domain::config::Config::load();
    let out = crate::common::memory::remember_at(
        &root,
        &cfg,
        Box::new(rhebok::contexts::embedding::OllamaEmbedder::new(&cfg.embed)),
        crate::common::memory::Remember {
            kind: rhebok::contexts::memory::MemoryKind::Fact,
            text: "PgBouncer runs in transaction mode in this deployment.".into(),
            title: None,
            project: None,
            confidence: 100,
            origin: rhebok::contexts::memory::Origin::User,
            session: None,
            source_hash: None,
            source_stamp: None,
            created: None,
        },
    )
    .unwrap();
    let rhebok::contexts::memory::Outcome::Saved { id } = out else {
        panic!("{out:?}")
    };
    let good_db = std::env::var("RHEBOK_DB").unwrap();

    unsafe { std::env::set_var("RHEBOK_DB", empty.path().join("db")) };
    let core = rhebok::contexts::retrieval::reach_of_memory::reach_of_memory(&cfg, &id);
    let http = get(addr, &format!("/api/memory/reach?id={id}"));
    unsafe { std::env::set_var("RHEBOK_DB", &good_db) };

    assert!(
        matches!(core, Err(DashboardError::Unavailable(_))),
        "{core:?}"
    );
    assert_eq!(http.0, 503, "{}", http.1);
}

#[test]
fn two_in_process_saves_queue_instead_of_refusing() {
    use rhebok::contexts::memory::write_requests::{save, SaveRequest};
    server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let _cleanup = RemoveOnDrop(root_of_shared_db().join("memory"));
    let cfg = rhebok::shared::domain::config::Config::load();
    let request = |kind: &str, text: String| SaveRequest {
        id: None,
        kind: kind.to_string(),
        text,
        scope: "global".to_string(),
        confidence: Some(100),
    };
    for round in 0..4 {
        let barrier = std::sync::Barrier::new(2);
        let lesson = format!("Round {round}: never comment code unless asked.");
        let fact = format!("Round {round}: PgBouncer runs in transaction mode.");
        let (first, second) = std::thread::scope(|s| {
            let a = s.spawn(|| {
                barrier.wait();
                save(&cfg, request("lesson", lesson.clone()))
            });
            let b = s.spawn(|| {
                barrier.wait();
                std::thread::sleep(std::time::Duration::from_millis(25));
                save(&cfg, request("fact", fact.clone()))
            });
            (a.join().unwrap(), b.join().unwrap())
        });
        assert!(first.is_ok(), "round {round}: {first:?}");
        assert!(second.is_ok(), "round {round}: {second:?}");
        let listed = rhebok::contexts::memory::view_memories::list(&cfg);
        let texts: Vec<&str> = listed
            .memories
            .iter()
            .map(|m| m.memory.text.as_str())
            .collect();
        assert!(texts.contains(&lesson.as_str()), "round {round}: {texts:?}");
        assert!(texts.contains(&fact.as_str()), "round {round}: {texts:?}");
    }
}

#[test]
fn the_embed_connection_test_reaches_the_configured_embedder_and_reports_it() {
    server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let path = rhebok::shared::domain::config::Config::config_path();
    let t = rhebok::contexts::installation::embed_setup::test(&path);
    assert!(t.ok, "{t:?}");
    assert_eq!(t.backend, "ollama");
    assert!(t.dimensions.is_some());
    assert!(t.error.is_none());
    let json = serde_json::to_value(&t).unwrap();
    assert!(json.get("error").is_none());
}

#[test]
fn the_ignore_preview_counts_the_skipped_files_a_pattern_would_hide() {
    server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let cfg = rhebok::shared::domain::config::Config::load();
    let p = rhebok::contexts::corpus::ignore_preview::preview(&cfg, "*.zip").unwrap();
    assert_eq!(p.error, None);
    assert_eq!(p.matches, 0);
}

const EMBED_ENV: [&str; 3] = [
    "RHEBOK_EMBED_URL",
    "RHEBOK_EMBED_MODEL",
    "RHEBOK_EMBED_TOKEN",
];

struct EmbedEnvCleared(Vec<(&'static str, Option<std::ffi::OsString>)>);

impl EmbedEnvCleared {
    fn new() -> Self {
        let saved = EMBED_ENV
            .iter()
            .map(|var| (*var, std::env::var_os(var)))
            .collect();
        for var in EMBED_ENV {
            unsafe { std::env::remove_var(var) };
        }
        Self(saved)
    }
}

impl Drop for EmbedEnvCleared {
    fn drop(&mut self) {
        for (var, value) in &self.0 {
            match value {
                Some(v) => unsafe { std::env::set_var(var, v) },
                None => unsafe { std::env::remove_var(var) },
            }
        }
    }
}

fn config_in(dir: &tempfile::TempDir, text: &str) -> std::path::PathBuf {
    let path = dir.path().join("config.toml");
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn the_embed_token_never_appears_in_any_config_answer() {
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let dir = tempfile::tempdir().unwrap();
    let path = config_in(&dir, "api_key = \"FILE-SECRET-77\"\n");
    let token = "TOKEN-SECRET-4242";
    let req: rhebok::contexts::settings::EmbedEndpoint =
        serde_json::from_value(serde_json::json!({
            "url": "http://127.0.0.1:9/v1",
            "model": "m",
            "token": token,
        }))
        .unwrap();
    let saved = rhebok::contexts::settings::set_embed_endpoint(&path, req).unwrap();
    let env_text = std::fs::read_to_string(dir.path().join("env")).unwrap();
    assert!(
        env_text.contains(token),
        "the token must be stored: {env_text}"
    );
    let saved_json = serde_json::to_string(&saved).unwrap();
    let viewed =
        serde_json::to_string(&rhebok::contexts::settings::show_config(&path).unwrap()).unwrap();
    for answer in [&saved_json, &viewed] {
        assert!(!answer.contains(token), "{answer}");
        assert!(!answer.contains("FILE-SECRET-77"), "{answer}");
    }
    assert_eq!(
        rhebok::contexts::settings::show_config(&path).unwrap().0["secrets"]["embed.token"],
        "set"
    );
}

#[test]
fn an_endpoint_url_without_a_model_and_token_is_unprocessable() {
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let dir = tempfile::tempdir().unwrap();
    let path = config_in(&dir, "");
    let req: rhebok::contexts::settings::EmbedEndpoint =
        serde_json::from_value(serde_json::json!({ "url": "http://127.0.0.1:9/v1" })).unwrap();
    let err = rhebok::contexts::settings::set_embed_endpoint(&path, req).unwrap_err();
    assert!(
        matches!(err, rhebok::shared::domain::dashboard_error::DashboardError::Unprocessable(e) if e.len() == 2)
    );
}

struct RestoreEnv(Vec<(&'static str, Option<std::ffi::OsString>)>);

impl RestoreEnv {
    fn point(vars: &[(&'static str, &std::path::Path)]) -> Self {
        let saved = vars
            .iter()
            .map(|(k, _)| (*k, std::env::var_os(k)))
            .collect();
        for (k, v) in vars {
            // SAFETY: every caller holds ENV_GUARD for the life of this value.
            unsafe { std::env::set_var(k, v) };
        }
        RestoreEnv(saved)
    }
}

impl Drop for RestoreEnv {
    fn drop(&mut self) {
        for (k, v) in &self.0 {
            // SAFETY: the caller still holds ENV_GUARD while this drops.
            unsafe {
                match v {
                    Some(v) => std::env::set_var(k, v),
                    None => std::env::remove_var(k),
                }
            }
        }
    }
}

fn private_data_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(
        notes.join("a.md"),
        "# Alpha\n\nPgBouncer runs in transaction mode.\n",
    )
    .unwrap();
    let ollama = common::fake_ollama();
    std::fs::write(
        dir.path().join("config.toml"),
        format!(
            "sources = [\"{}\"]\nindex_transcripts = false\nindex_codex_sessions = false\n\n[embed]\nollama_url = \"{ollama}\"\n",
            notes.display()
        ),
    )
    .unwrap();
    dir
}

#[test]
fn an_index_run_is_visible_to_a_reader_that_did_not_start_it() {
    server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let dir = private_data_dir();
    let db = dir.path().join("db");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let _env = RestoreEnv::point(&[
        ("RHEBOK_DB", &db),
        ("RHEBOK_CONFIG", &dir.path().join("config.toml")),
        ("HOME", &home),
        ("CODEX_HOME", &home),
    ]);
    let cli = std::path::Path::new(env!("CARGO_BIN_EXE_rhebok"));

    let started = rhebok::contexts::corpus::index_runs::start(&db, cli, false).unwrap();
    assert!(started.started);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    let view = loop {
        let view = rhebok::contexts::corpus::index_runs::run_status(&db);
        if view.run.as_ref().is_some_and(|r| r.finished) {
            break view;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the index never finished: {view:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let run = view.run.unwrap();
    assert_eq!(run.pid, started.pid);
    assert_eq!(run.ok, Some(true), "{run:?}");
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(db.with_extension("indexrun").is_file());
}

#[test]
fn a_run_whose_process_died_unrecorded_reads_as_finished_and_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("db");
    let pid = common::dead_pid();
    std::fs::write(
        db.with_extension("indexrun"),
        serde_json::json!({
            "pid": pid, "reindex": false, "started_at": 1,
            "finished": false, "ok": null, "code": null, "log": "x.log",
        })
        .to_string(),
    )
    .unwrap();
    let run = rhebok::contexts::corpus::index_runs::run_status(&db)
        .run
        .unwrap();
    assert!(run.finished, "{run:?}");
    assert_eq!(run.ok, None);
    assert_eq!(run.code, None);
}

#[test]
fn a_run_whose_pid_now_belongs_to_another_program_reads_as_finished_and_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("db");
    for pid in [std::process::id(), 1] {
        std::fs::write(
            db.with_extension("indexrun"),
            serde_json::json!({
                "pid": pid, "reindex": false, "started_at": 1,
                "finished": false, "ok": null, "code": null, "log": "x.log",
            })
            .to_string(),
        )
        .unwrap();
        let run = rhebok::contexts::corpus::index_runs::run_status(&db)
            .run
            .unwrap();
        assert!(run.finished, "{run:?}");
        assert_eq!((run.ok, run.code), (None, None));
    }
}

struct StoppedOnDrop(std::process::Child);

impl Drop for StoppedOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn a_process_that_looks_like_an_index(dir: &std::path::Path) -> StoppedOnDrop {
    use std::os::unix::process::CommandExt;
    std::fs::write(dir.join("index"), "read _\n").unwrap();
    let child = std::process::Command::new("sh")
        .arg0("rhebok")
        .arg("index")
        .current_dir(dir)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    StoppedOnDrop(child)
}

#[test]
fn a_running_index_keeps_its_run_unfinished_and_the_view_carries_no_started_at() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("db");
    let index = a_process_that_looks_like_an_index(dir.path());
    let pid = index.0.id();
    std::fs::write(
        db.with_extension("indexrun"),
        serde_json::json!({
            "pid": pid, "reindex": true, "started_at": 1,
            "finished": false, "ok": null, "code": null, "log": "x.log",
        })
        .to_string(),
    )
    .unwrap();
    let view = rhebok::contexts::corpus::index_runs::run_status(&db);
    assert!(!view.run.as_ref().unwrap().finished);
    let v = serde_json::to_value(&view).unwrap();
    assert_eq!(
        v,
        serde_json::json!({ "run": {
            "pid": pid, "reindex": true, "finished": false,
            "ok": null, "code": null, "log": "x.log",
        }})
    );
}

#[test]
fn a_missing_cli_is_an_install_fix_not_a_server_error() {
    server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let dir = private_data_dir();
    let db = dir.path().join("db");
    let _env = RestoreEnv::point(&[
        ("RHEBOK_DB", &db),
        ("RHEBOK_CONFIG", &dir.path().join("config.toml")),
    ]);
    let nope = dir.path().join("nope/rhebok");
    let fix_of = |e: rhebok::shared::domain::dashboard_error::DashboardError| match e {
        rhebok::shared::domain::dashboard_error::DashboardError::CliMissing { fix } => fix,
        other => panic!("expected CliMissing, got {other:?}"),
    };
    let fix = fix_of(rhebok::contexts::corpus::index_runs::start(&db, &nope, false).unwrap_err());
    assert!(!fix.is_empty());
    assert!(fix.contains("install"), "{fix}");

    let env = agent_env(dir.path());
    let fix =
        fix_of(rhebok::contexts::installation::update_runs::start(&env.paths, &nope).unwrap_err());
    assert!(!fix.is_empty());

    let view = rhebok::contexts::diagnostics::show_installation(
        &dir.path().join("config.toml"),
        &env,
        &nope,
    );
    let binary = view.checks.iter().find(|c| c.name == "binary").unwrap();
    assert!(!binary.ok);
    assert_eq!(view.exe, nope);

    let plain = dir.path().join("plain.txt");
    std::fs::write(&plain, "x").unwrap();
    assert!(matches!(
        rhebok::contexts::corpus::index_runs::start(&db, &plain, false),
        Err(rhebok::shared::domain::dashboard_error::DashboardError::CliMissing { .. })
    ));
}

#[test]
fn two_saves_from_the_same_etag_never_both_land() {
    use rhebok::contexts::settings::{save_config as save, ConfigSave};
    use rhebok::shared::domain::dashboard_error::DashboardError;
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let dir = tempfile::tempdir().unwrap();
    let original = "[hook]\nthreshold = 0.7\n";
    let request = |etag: &str, key: &str, value: serde_json::Value| ConfigSave {
        etag: etag.to_string(),
        set: serde_json::Map::from_iter([(key.to_string(), value)]),
        unset: Vec::new(),
    };
    for round in 0..25 {
        let path = config_in(&dir, original);
        let etag = rhebok::contexts::settings::edit::etag_of(Some(original));
        let barrier = std::sync::Barrier::new(2);
        let (threshold, quality) = std::thread::scope(|s| {
            let a = s.spawn(|| {
                barrier.wait();
                save(
                    &path,
                    request(&etag, "hook.threshold", serde_json::json!(0.6)),
                )
            });
            let b = s.spawn(|| {
                barrier.wait();
                save(&path, request(&etag, "hook.quality", serde_json::json!(2)))
            });
            (a.join().unwrap(), b.join().unwrap())
        });
        let written = std::fs::read_to_string(&path).unwrap();
        let threshold_landed = written.contains("threshold = 0.6");
        let quality_landed = written.contains("quality = 2");
        match (&threshold, &quality) {
            (Ok(_), Err(DashboardError::ConfigChanged { .. })) => {
                assert!(
                    threshold_landed && !quality_landed,
                    "round {round}: {written}"
                )
            }
            (Err(DashboardError::ConfigChanged { .. }), Ok(_)) => {
                assert!(
                    quality_landed && !threshold_landed,
                    "round {round}: {written}"
                )
            }
            other => panic!("round {round}: exactly one save must land, got {other:?}\n{written}"),
        }
    }
}

#[test]
fn a_save_that_replaces_a_near_duplicate_names_what_it_replaced() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let _cleanup = RemoveOnDrop(root_of_shared_db().join("memory"));
    let save = |text: &str| {
        post_body(
            addr,
            "/api/memory/save",
            None,
            &serde_json::json!({ "kind": "lesson", "text": text, "scope": "global", "confidence": 100 })
                .to_string(),
        )
    };
    let (status, body) = save("Never comment code unless asked.");
    assert_eq!(status, 200, "{body}");
    assert_eq!(json(&body)["outcome"], "saved", "{body}");

    let (status, body) = save("Squash every pull request to one commit.");
    assert_eq!(status, 200, "{body}");
    let v = json(&body);
    assert_eq!(v["outcome"], "replaced", "{v}");
    assert!(v["id"].is_string(), "{v}");
    assert!(
        v["previous_title"].as_str().is_some_and(|t| !t.is_empty()),
        "{v}"
    );
}

fn run_the_cli_under_a_record_naming_it(db: &std::path::Path) -> std::process::ExitStatus {
    let cli = env!("CARGO_BIN_EXE_rhebok");
    let mut child = std::process::Command::new("sh")
        .args(["-c", "read _ && exec \"$0\" index", cli])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::fs::write(
        db.with_extension("indexrun"),
        serde_json::json!({
            "pid": child.id(), "reindex": false, "started_at": 1,
            "finished": false, "ok": null, "code": null, "log": "x.log",
        })
        .to_string(),
    )
    .unwrap();
    child.stdin.take().unwrap().write_all(b"go\n").unwrap();
    child.wait().unwrap()
}

#[test]
fn an_index_records_its_own_outcome_when_nobody_reaps_it() {
    server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EmbedEnvCleared::new();
    let dir = private_data_dir();
    let db = dir.path().join("db");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let _env = RestoreEnv::point(&[
        ("RHEBOK_DB", &db),
        ("RHEBOK_CONFIG", &dir.path().join("config.toml")),
        ("HOME", &home),
        ("CODEX_HOME", &home),
    ]);

    let status = run_the_cli_under_a_record_naming_it(&db);
    assert!(status.success(), "{status:?}");
    let run = rhebok::contexts::corpus::index_runs::run_status(&db)
        .run
        .unwrap();
    assert_eq!(
        (run.finished, run.ok, run.code),
        (true, Some(true), Some(0)),
        "{run:?}"
    );

    let held = rhebok::shared::infrastructure::index_lock::IndexLock::acquire(&db)
        .expect("the test takes the index lock");
    let status = run_the_cli_under_a_record_naming_it(&db);
    drop(held);
    assert_eq!(status.code(), Some(1), "{status:?}");
    let run = rhebok::contexts::corpus::index_runs::run_status(&db)
        .run
        .unwrap();
    assert_eq!(
        (run.finished, run.ok, run.code),
        (true, Some(false), Some(1)),
        "{run:?}"
    );
}

struct EntityGraphFixture {
    _dir: tempfile::TempDir,
    snap: rhebok::shared::infrastructure::store::query::GraphSnapshot,
    docs: Vec<String>,
}

fn entity_graph_fixture(mentions: &[(usize, &str, &str)]) -> EntityGraphFixture {
    use rhebok::shared::domain::model::{Document, SourceType};
    let (dir, idx, _calls) = common::setup();
    let docs: Vec<Document> = (0..4)
        .map(|i| {
            Document::new(
                SourceType::Markdown,
                &format!("file:///n/{i}.md"),
                &format!("n{i}"),
                &format!("plain filler number {i}"),
            )
        })
        .collect();
    idx.index_documents(&docs).unwrap();
    let rows = idx.store().all_rows_for_pack().unwrap();
    for (doc, name, kind) in mentions {
        let chunk = rows
            .iter()
            .map(|(r, _)| r)
            .find(|r| r.doc_id == docs[*doc].id)
            .unwrap();
        idx.store()
            .mention_entity(&chunk.chunk_id, name, kind)
            .unwrap();
    }
    let snap = idx.store().graph_snapshot().unwrap();
    EntityGraphFixture {
        _dir: dir,
        snap,
        docs: docs.into_iter().map(|d| d.id).collect(),
    }
}

fn standard_mentions() -> Vec<(usize, &'static str, &'static str)> {
    vec![
        (0, "Graham Kendall", "person"),
        (1, "Graham Kendall", "person"),
        (2, "graham  kendall's", "name"),
        (3, "Lone Person", "person"),
        (3, "alpha", "project"),
    ]
}

#[test]
fn the_graph_returns_only_linkable_entities_by_default() {
    use rhebok::contexts::diagnostics::graph::{from_snapshot, DEFAULT_MIN_DOCS};
    let f = entity_graph_fixture(&standard_mentions());
    let g = from_snapshot(f.snap, DEFAULT_MIN_DOCS);

    let mut names: Vec<&str> = g.entities.iter().map(|e| e.name.as_str()).collect();
    names.sort();
    assert_eq!(names, vec!["Graham Kendall", "alpha"]);

    let graham = g
        .entities
        .iter()
        .find(|e| e.name == "Graham Kendall")
        .unwrap();
    assert_eq!(graham.kind, "person");
    assert_eq!(graham.docs, 3);

    let mut sources: Vec<&str> = g
        .edges
        .iter()
        .filter(|e| e.kind == "mentions" && e.to == graham.id)
        .map(|e| e.from.as_str())
        .collect();
    sources.sort();
    let mut expected: Vec<&str> = f.docs[..3].iter().map(String::as_str).collect();
    expected.sort();
    assert_eq!(sources, expected);

    let kept: std::collections::HashSet<&str> = g.entities.iter().map(|e| e.id.as_str()).collect();
    assert!(
        g.edges
            .iter()
            .filter(|e| e.kind == "mentions")
            .all(|e| kept.contains(e.to.as_str())),
        "no mentions edge may point at an entity the graph dropped"
    );
}

#[test]
fn min_docs_one_returns_every_entity() {
    use rhebok::contexts::diagnostics::graph::from_snapshot;
    let f = entity_graph_fixture(&standard_mentions());
    let g = from_snapshot(f.snap, 1);
    let mut names: Vec<&str> = g.entities.iter().map(|e| e.name.as_str()).collect();
    names.sort();
    assert_eq!(names, vec!["Graham Kendall", "Lone Person", "alpha"]);
}

#[test]
fn one_name_stored_under_two_kinds_is_one_node_with_the_most_frequent_kind_and_name() {
    use rhebok::contexts::diagnostics::graph::from_snapshot;
    let f = entity_graph_fixture(&[
        (0, "Zed Quill", "name"),
        (1, "Zed Quill", "name"),
        (2, "zed quill", "person"),
        (3, "zed quill", "person"),
        (0, "Mia Ray", "person"),
        (1, "mia ray", "name"),
    ]);
    let g = from_snapshot(f.snap, 2);
    let zed = g
        .entities
        .iter()
        .filter(|e| e.name.eq_ignore_ascii_case("zed quill"))
        .collect::<Vec<_>>();
    assert_eq!(zed.len(), 1, "one node per normalised name");
    assert_eq!(zed[0].docs, 4);
    let mia = g
        .entities
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case("mia ray"))
        .unwrap();
    assert_eq!(mia.kind, "name", "a kind tie breaks lexically");
    assert_eq!(mia.name, "Mia Ray", "a name tie breaks lexically");
}

#[test]
fn the_graph_endpoint_reads_min_docs_from_the_query() {
    let addr = server_over_temp_corpus();
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    for path in [
        "/api/graph",
        "/api/graph?min_docs=1",
        "/api/graph?min_docs=x",
    ] {
        let (status, body) = get(addr, path);
        assert_eq!(status, 200, "{path}");
        let g: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(g["entities"].is_array(), "{path}");
    }
}

#[test]
fn the_graph_caps_its_entities_keeps_the_most_linked_and_reports_the_total() {
    use rhebok::contexts::diagnostics::graph::{from_snapshot, MAX_GRAPH_ENTITIES};
    let f = entity_graph_fixture(&standard_mentions());
    let mut snap = f.snap;
    let doc = snap.nodes[0].id.clone();
    let other = snap.nodes[1].id.clone();
    for i in 0..(MAX_GRAPH_ENTITIES + 5) {
        let id = format!("name:filler {i:04}");
        snap.entities
            .push(rhebok::shared::infrastructure::store::query::GraphEntity {
                id: id.clone(),
                name: format!("filler {i:04}"),
                kind: "name".into(),
            });
        for d in [&doc, &other] {
            snap.edges
                .push(rhebok::shared::infrastructure::store::query::GraphEdge {
                    from: d.clone(),
                    to: id.clone(),
                    kind: "mentions".into(),
                });
        }
    }
    snap.entities
        .push(rhebok::shared::infrastructure::store::query::GraphEntity {
            id: "project:orphan".into(),
            name: "orphan".into(),
            kind: "project".into(),
        });
    snap.edges
        .push(rhebok::shared::infrastructure::store::query::GraphEdge {
            from: doc.clone(),
            to: "project:orphan".into(),
            kind: "mentions".into(),
        });
    let g = from_snapshot(snap, 2);
    assert_eq!(g.entities.len(), MAX_GRAPH_ENTITIES + 2);
    assert_eq!(g.entities_shown as usize, MAX_GRAPH_ENTITIES);
    assert_eq!(g.entities_total as usize, MAX_GRAPH_ENTITIES + 6);
    assert!(g.entities.iter().any(|e| e.id == "project:orphan"));
    assert!(g
        .edges
        .iter()
        .any(|e| e.kind == "mentions" && e.to == "project:orphan"));
    assert_eq!(
        g.entities[0].name, "Graham Kendall",
        "the entity in the most documents is kept first"
    );
    assert!(
        g.entities.iter().any(|e| e.name == "filler 0398")
            && !g.entities.iter().any(|e| e.name == "filler 0399"),
        "ties break on id, so the cut is deterministic"
    );
    let kept: std::collections::HashSet<&str> = g.entities.iter().map(|e| e.id.as_str()).collect();
    assert!(g
        .edges
        .iter()
        .filter(|e| e.kind == "mentions")
        .all(|e| kept.contains(e.to.as_str())));
}

#[test]
fn with_entities_off_the_graph_draws_no_extracted_entity_but_keeps_the_others() {
    use rhebok::contexts::diagnostics::graph::from_snapshot_for;
    let mut mentions = standard_mentions();
    mentions.push((0, "alpha", "project"));
    let off = rhebok::shared::domain::config::Config::default();
    let f = entity_graph_fixture(&mentions);
    let snap = f.snap.clone();
    let g = from_snapshot_for(&off, snap, 1);
    let names: Vec<&str> = g.entities.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["alpha"]);
    assert_eq!((g.entities_total, g.entities_shown), (0, 0));
    let kept: std::collections::HashSet<&str> = g.entities.iter().map(|e| e.id.as_str()).collect();
    assert!(g
        .edges
        .iter()
        .filter(|e| e.kind == "mentions")
        .all(|e| kept.contains(e.to.as_str())));

    let mut on = rhebok::shared::domain::config::Config::default();
    on.entities.enabled = true;
    let g = from_snapshot_for(&on, f.snap, 1);
    let mut names: Vec<&str> = g.entities.iter().map(|e| e.name.as_str()).collect();
    names.sort();
    assert_eq!(names, vec!["Graham Kendall", "Lone Person", "alpha"]);
}

struct SpawnedDashboard {
    child: std::process::Child,
    addr: std::net::SocketAddr,
}

impl Drop for SpawnedDashboard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn_dashboard(dir: &std::path::Path) -> SpawnedDashboard {
    use std::io::BufRead;
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_rhebok"))
        .env("RHEBOK_DB", dir.join("db"))
        .env("RHEBOK_CONFIG", dir.join("config.toml"))
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home)
        .env("CODEX_HOME", home.join(".codex"))
        .env("ORT_DYLIB_PATH", "/nonexistent")
        .env_remove("RHEBOK_EMBED_URL")
        .env_remove("RHEBOK_EMBED_MODEL")
        .env_remove("RHEBOK_EMBED_TOKEN")
        .args(["dashboard", "--port", "0", "--no-open"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut first = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut first)
        .unwrap();
    let addr = first
        .trim()
        .rsplit("http://")
        .next()
        .unwrap()
        .parse()
        .unwrap();
    SpawnedDashboard { child, addr }
}

const GEMMA_CONFIG: &str = "sources = []\nindex_transcripts = false\nindex_codex_sessions = false\n\n[embed]\nollama_url = \"http://127.0.0.1:1\"\nmodel = \"embeddinggemma-2:270m-bf16-text\"\ndimensions = 512\n";

#[test]
fn the_local_embed_view_names_a_missing_runtime_and_missing_model_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.toml"), GEMMA_CONFIG).unwrap();
    let dashboard = spawn_dashboard(dir.path());

    let (status, body) = get(dashboard.addr, "/api/embed/local");
    assert_eq!(status, 200, "{body}");
    let v = json(&body);
    assert_eq!(v["supported"], cfg!(feature = "local-embed"), "{v}");
    if v["supported"] == false {
        assert!(v["reason"].is_string(), "{v}");
    } else {
        assert!(v["reason"].is_null(), "{v}");
    }
    assert!(v["runtime"].is_null(), "{v}");
    let files = v["files"].as_str().unwrap();
    assert!(files.contains("missing"), "{v}");
    assert!(v["server"].is_null(), "{v}");
    assert!(v["load_failure"].is_null(), "{v}");
    assert_eq!(v["backend"], "ollama", "{v}");
    assert_eq!(v["gemma"], true, "{v}");
    assert!(
        v["process"]
            .as_str()
            .unwrap()
            .contains("cannot start until the model files are in place"),
        "{v}"
    );
    assert_eq!(
        v["setup"],
        serde_json::json!({ "running": false, "ok": null, "code": null, "log": null, "error": null }),
        "{v}"
    );
}

#[test]
fn local_embedding_setup_is_refused_from_a_foreign_origin_and_its_failure_is_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    std::fs::write(&config, GEMMA_CONFIG).unwrap();
    let dashboard = spawn_dashboard(dir.path());

    let (status, body) = post(
        dashboard.addr,
        "/api/embed/local",
        Some("http://evil.example"),
    );
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("origin"), "{body}");
    let untouched = json(&get(dashboard.addr, "/api/embed/local").1)["setup"].clone();
    assert_eq!(untouched["running"], false, "{untouched}");
    assert!(untouched["ok"].is_null(), "{untouched}");

    let origin = own_origin(dashboard.addr);
    let (status, body) = post(dashboard.addr, "/api/embed/local", Some(&origin));
    assert_eq!(status, 202, "{body}");
    assert_eq!(json(&body)["started"], true, "{body}");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let setup = loop {
        let (_, body) = get(dashboard.addr, "/api/embed/local");
        let setup = json(&body)["setup"].clone();
        if setup["running"] == false && !setup["ok"].is_null() {
            break setup;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "setup never finished: {body}"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    assert_eq!(setup["ok"], false, "{setup}");
    assert_ne!(setup["code"], 0, "{setup}");
    let error = setup["error"].as_str().unwrap_or_default();
    if cfg!(feature = "local-embed") {
        assert!(
            error.contains(rhebok::contexts::embedding::onnx::RUNTIME_INSTALL),
            "{setup}"
        );
    } else {
        assert!(!error.is_empty(), "{setup}");
    }
    assert!(!error.contains('\n'), "{setup}");
    assert_eq!(std::fs::read_to_string(&config).unwrap(), GEMMA_CONFIG);
    assert!(!dir.path().join("models").exists());
    let log = std::fs::read_to_string(dir.path().join("db.log")).unwrap();
    if cfg!(feature = "local-embed") {
        assert!(
            log.contains(rhebok::contexts::embedding::onnx::RUNTIME_INSTALL),
            "{log}"
        );
    }
}

#[cfg(unix)]
#[test]
fn local_embedding_setup_spawns_embed_setup_without_yes_refuses_a_second_and_records_the_exit() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("db");
    let cli = dir.path().join("fake-rhebok");
    let argv = dir.path().join("argv");
    let go = dir.path().join("go");
    std::fs::write(
        &cli,
        format!(
            "#!/bin/sh\necho \"$@\" > '{}'\nwhile [ ! -f '{}' ]; do sleep 0.05; done\nexit 3\n",
            argv.display(),
            go.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();

    use rhebok::contexts::installation::embed_setup::{local_setup_status, start_local_setup};
    assert!(!local_setup_status(&db).running);
    let config = dir.path().join("config.toml");
    let started = start_local_setup(&db, &config, &cli).unwrap();
    assert!(started.started);
    assert!(local_setup_status(&db).running);
    assert!(matches!(
        start_local_setup(&db, &config, &cli),
        Err(rhebok::shared::domain::dashboard_error::DashboardError::Conflict(_))
    ));

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !argv.is_file() || std::fs::read_to_string(&argv).unwrap().is_empty() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let line = std::fs::read_to_string(&argv).unwrap();
    assert_eq!(
        line.trim(),
        format!(
            "embed-setup --outcome-file {}",
            db.with_extension("embedsetup.outcome").display()
        ),
        "{line}"
    );
    assert!(!line.contains("--yes"), "{line}");
    assert!(!line.contains("install"), "{line}");

    std::fs::write(&go, "").unwrap();
    let status = loop {
        let status = local_setup_status(&db);
        if !status.running {
            break status;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(status.ok, Some(false));
    assert_eq!(status.code, Some(3));
    assert_eq!(
        status.log.as_deref(),
        Some(db.with_extension("log").to_str().unwrap())
    );
    let again = start_local_setup(&db, &config, &cli).unwrap();
    assert!(again.started);
}

#[test]
fn local_embedding_setup_is_refused_for_a_saved_model_that_is_not_gemma() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    let qwen = "sources = []\nindex_transcripts = false\nindex_codex_sessions = false\n\n[embed]\nollama_url = \"http://127.0.0.1:1\"\nmodel = \"qwen3-embedding:0.6b\"\n";
    std::fs::write(&config, qwen).unwrap();
    let dashboard = spawn_dashboard(dir.path());

    let origin = own_origin(dashboard.addr);
    let (status, body) = post(dashboard.addr, "/api/embed/local", Some(&origin));
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        json(&body)["error"],
        rhebok::contexts::embedding::LOCAL_GEMMA_ONLY,
        "{body}"
    );
    assert_eq!(std::fs::read_to_string(&config).unwrap(), qwen);
    assert!(!dir.path().join("config.toml.bak").exists());
    assert!(!dir.path().join("db.embedsetup").exists());
    let setup = json(&get(dashboard.addr, "/api/embed/local").1)["setup"].clone();
    assert!(setup["log"].is_null(), "{setup}");
}

#[test]
fn local_embedding_setup_is_refused_for_a_config_that_runs_the_default_model() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    let default_model = "sources = []\nindex_transcripts = false\nindex_codex_sessions = false\n\n[embed]\nollama_url = \"http://127.0.0.1:1\"\n";
    std::fs::write(&config, default_model).unwrap();
    let dashboard = spawn_dashboard(dir.path());

    let origin = own_origin(dashboard.addr);
    let (status, body) = post(dashboard.addr, "/api/embed/local", Some(&origin));
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        json(&body)["error"],
        rhebok::contexts::embedding::LOCAL_GEMMA_ONLY,
        "{body}"
    );
    assert_eq!(std::fs::read_to_string(&config).unwrap(), default_model);
    assert!(!dir.path().join("config.toml.bak").exists());
    assert!(!dir.path().join("db.embedsetup").exists());
}

#[test]
fn the_local_embed_view_names_a_missing_runtime_once_the_model_files_are_in_place() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.toml"), GEMMA_CONFIG).unwrap();
    let models = dir.path().join("models").join("embeddinggemma-2");
    std::fs::create_dir_all(&models).unwrap();
    for file in rhebok::contexts::embedding::local_model::files::FILES {
        std::fs::File::create(models.join(file.local))
            .unwrap()
            .set_len(file.bytes)
            .unwrap();
    }
    let dashboard = spawn_dashboard(dir.path());

    let v = json(&get(dashboard.addr, "/api/embed/local").1);
    assert_eq!(v["files"], "ok", "{v}");
    assert_eq!(
        v["process"],
        rhebok::contexts::embedding::onnx::PROCESS_NEEDS_RUNTIME,
        "{v}"
    );
}
