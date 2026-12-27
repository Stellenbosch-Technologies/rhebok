use rhebok::contexts::embedding::{Embedder, OpenAiEmbedder};
use rhebok::shared::domain::config::EmbedConfig;
use rhebok::shared::infrastructure::env_file::RemoteEmbed;
use std::io::{Read, Write};

fn stub(status: &'static str, body: &'static str) -> (String, std::sync::mpsc::Receiver<String>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut buf = [0u8; 65536];
            let n = stream.read(&mut buf).unwrap_or(0);
            let _ = tx.send(String::from_utf8_lossy(&buf[..n]).to_string());
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    (format!("http://{addr}"), rx)
}

fn cfg() -> EmbedConfig {
    let mut c = rhebok::shared::domain::config::Config::default().embed;
    c.model = "qwen3-embedding:0.6b".into();
    c.dimensions = 2;
    c
}

fn remote(url: &str) -> RemoteEmbed {
    RemoteEmbed {
        url: url.into(),
        model: "wire-name".into(),
        token: Some("tok".into()),
    }
}

#[test]
fn documents_are_embedded_and_the_token_is_sent() {
    let (url, rx) = stub(
        "200 OK",
        r#"{"data":[{"index":0,"embedding":[3.0,4.0]},{"index":1,"embedding":[1.0,0.0]}]}"#,
    );
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let out = e.embed_documents(&["a".into(), "b".into()]).unwrap();
    assert_eq!(out.len(), 2);
    assert!((out[0][0] - 0.6).abs() < 1e-5, "{:?}", out[0]);
    let req = rx.recv().unwrap();
    assert!(req.contains("POST /v1/embeddings"), "{req}");
    assert!(
        req.lines()
            .any(|l| l.eq_ignore_ascii_case("authorization: Bearer tok")),
        "{req}"
    );
    assert!(req.contains("\"model\":\"wire-name\""), "{req}");
}

#[test]
fn an_out_of_order_response_is_reordered_by_index() {
    let (url, _rx) = stub(
        "200 OK",
        r#"{"data":[{"index":1,"embedding":[0.0,1.0]},{"index":0,"embedding":[1.0,0.0]}]}"#,
    );
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let out = e
        .embed_documents(&["first".into(), "second".into()])
        .unwrap();
    assert_eq!(
        out[0],
        vec![1.0, 0.0],
        "row 0 must be the item with index 0"
    );
    assert_eq!(out[1], vec![0.0, 1.0]);
}

#[test]
fn a_short_response_is_refused() {
    let (url, _rx) = stub("200 OK", r#"{"data":[{"index":0,"embedding":[1.0,0.0]}]}"#);
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let err = e
        .embed_documents(&["a".into(), "b".into()])
        .unwrap_err()
        .to_string();
    assert!(err.contains("1 embeddings for 2 inputs"), "{err}");
}

#[test]
fn a_rejected_token_says_so() {
    let (url, _rx) = stub("401 Unauthorized", r#"{"error":{"message":"no token"}}"#);
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let err = format!("{:#}", e.embed_query("q").unwrap_err());
    assert!(err.contains("token"), "a 401 must name the token: {err}");
}

#[test]
fn model_id_reports_the_configured_identity_not_the_wire_name() {
    let e = OpenAiEmbedder::new(&cfg(), &remote("http://127.0.0.1:1"));
    assert_eq!(e.model_id(), "qwen3-embedding:0.6b@2+qwen3");
}

#[test]
fn a_duplicated_index_is_refused_rather_than_paired_by_guesswork() {
    let (url, _rx) = stub(
        "200 OK",
        r#"{"data":[{"index":0,"embedding":[1.0,0.0]},{"index":0,"embedding":[0.0,1.0]}]}"#,
    );
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let err = e
        .embed_documents(&["a".into(), "b".into()])
        .unwrap_err()
        .to_string();
    assert!(err.contains("indices [0, 0]"), "{err}");
}

#[test]
fn a_gap_in_the_indices_is_refused() {
    let (url, _rx) = stub(
        "200 OK",
        r#"{"data":[{"index":0,"embedding":[1.0,0.0]},{"index":2,"embedding":[0.0,1.0]}]}"#,
    );
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let err = e
        .embed_documents(&["a".into(), "b".into()])
        .unwrap_err()
        .to_string();
    assert!(err.contains("indices [0, 2]"), "{err}");
}

#[test]
fn an_item_missing_its_index_cannot_collide_with_another() {
    let (url, _rx) = stub(
        "200 OK",
        r#"{"data":[{"index":1,"embedding":[1.0,0.0]},{"embedding":[0.0,1.0]}]}"#,
    );
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let err = e
        .embed_documents(&["a".into(), "b".into()])
        .unwrap_err()
        .to_string();
    assert!(err.contains("indices [1, 1]"), "{err}");
}

#[test]
fn warming_a_remote_that_never_answers_gives_up_on_the_query_timeout() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let held: Vec<_> = listener.incoming().collect();
        drop(held);
    });
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let started = std::time::Instant::now();
    e.warm().unwrap();
    let waited = started.elapsed();
    assert!(
        waited < std::time::Duration::from_secs(10),
        "SessionStart waits on warm; it took {waited:?}"
    );
}

#[test]
fn for_config_picks_ollama_when_no_remote_is_set() {
    let c = cfg();
    let e = rhebok::contexts::embedding::for_config(&c).unwrap();
    assert_eq!(e.model_id(), "qwen3-embedding:0.6b@2+qwen3");
}

#[test]
fn for_config_refuses_when_the_env_file_was_broken() {
    let mut c = cfg();
    c.remote_error = Some("RHEBOK_EMBED_TOKEN is not set".into());
    let Err(err) = rhebok::contexts::embedding::for_config(&c) else {
        panic!("a broken env file must refuse, not fall back to ollama");
    };
    let err = err.to_string();
    assert!(err.contains("RHEBOK_EMBED_TOKEN"), "{err}");
}

#[test]
fn for_config_sends_to_the_remote_when_one_is_set() {
    let (url, rx) = stub("200 OK", r#"{"data":[{"index":0,"embedding":[1.0,0.0]}]}"#);
    let mut c = cfg();
    c.remote = Some(remote(&url));
    let e = rhebok::contexts::embedding::for_config(&c).unwrap();
    let _ = e.embed_query("q");
    let req = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the remote stub must receive the query");
    assert!(req.contains("POST /v1/embeddings"), "{req}");
}

#[test]
fn a_query_the_endpoint_never_answers_is_recognised_as_a_timeout() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let held: Vec<_> = listener.incoming().collect();
        drop(held);
    });
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let err = e.embed_query("q").unwrap_err();
    assert!(rhebok::contexts::embedding::timed_out(&err), "{err:#}");
}

#[test]
fn a_refused_connection_is_not_mistaken_for_a_timeout() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let err = e.embed_query("q").unwrap_err();
    assert!(!rhebok::contexts::embedding::timed_out(&err), "{err:#}");
}

#[test]
fn an_unserved_model_names_rhebok_embed_model() {
    let (url, _rx) = stub("404 Not Found", r#"{"error":"model not found"}"#);
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let err = format!("{:#}", e.embed_query("q").unwrap_err());
    assert!(err.contains("RHEBOK_EMBED_MODEL"), "{err}");
}

#[test]
fn a_busy_server_is_not_blamed_on_the_model_name() {
    let (url, _rx) = stub("503 Service Unavailable", r#"{"error":"loading"}"#);
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let err = format!("{:#}", e.embed_query("q").unwrap_err());
    assert!(err.contains("503"), "{err}");
    assert!(!err.contains("RHEBOK_EMBED_MODEL"), "{err}");
}

#[test]
fn a_forbidden_token_says_so() {
    let (url, _rx) = stub("403 Forbidden", r#"{"error":"forbidden"}"#);
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let err = format!("{:#}", e.embed_query("q").unwrap_err());
    assert!(err.contains("rejected the token"), "{err}");
}

#[test]
fn a_token_with_a_newline_is_blamed_on_the_token_not_the_network() {
    let (url, _rx) = stub("200 OK", r#"{"data":[{"index":0,"embedding":[1.0,0.0]}]}"#);
    let mut r = remote(&url);
    r.token = Some("tok\n".into());
    let e = OpenAiEmbedder::new(&cfg(), &r);
    let err = format!("{:#}", e.embed_query("q").unwrap_err());
    assert!(err.contains("RHEBOK_EMBED_TOKEN"), "{err}");
    assert!(!err.contains("unreachable"), "{err}");
}

#[test]
fn a_reply_that_is_not_json_names_the_endpoint() {
    let (url, _rx) = stub("200 OK", "<html>proxy login</html>");
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let err = format!("{:#}", e.embed_query("q").unwrap_err());
    assert!(err.contains(&url) && err.contains("not JSON"), "{err}");
}

#[test]
fn a_timeout_is_reported_as_slow_not_unreachable() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let held: Vec<_> = listener.incoming().collect();
        drop(held);
    });
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let err = format!("{:#}", e.embed_query("q").unwrap_err());
    assert!(err.contains("did not answer in time"), "{err}");
    assert!(!err.contains("unreachable"), "{err}");
}

#[test]
fn without_a_token_no_authorization_header_is_sent() {
    let (url, rx) = stub("200 OK", r#"{"data":[{"index":0,"embedding":[3.0,4.0]}]}"#);
    let mut r = remote(&url);
    r.token = None;
    let e = OpenAiEmbedder::new(&cfg(), &r);
    e.embed_documents(&["a".into()]).unwrap();
    let req = rx.recv().unwrap();
    assert!(
        !req.to_ascii_lowercase().contains("authorization:"),
        "{req}"
    );
}

fn scripted(
    answers: Vec<(&'static str, &'static str)>,
) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut buf = [0u8; 65536];
            let _ = stream.read(&mut buf);
            let n = counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let (status, body) = answers[n.min(answers.len() - 1)];
            if status == "DROP" {
                drop(stream);
                continue;
            }
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    (url, seen)
}

const ONE_ROW: &str = r#"{"data":[{"index":0,"embedding":[3.0,4.0]}]}"#;
const UNAVAILABLE: (&str, &str) = ("503 Service Unavailable", r#"{"error":"loading"}"#);

fn requests(seen: &std::sync::atomic::AtomicUsize) -> usize {
    seen.load(std::sync::atomic::Ordering::SeqCst)
}

#[test]
fn a_bulk_embed_survives_one_transient_answer() {
    for status in ["503 Service Unavailable", "429 Too Many Requests"] {
        let (url, seen) = scripted(vec![(status, r#"{"error":"busy"}"#), ("200 OK", ONE_ROW)]);
        let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
        let out = e.embed_documents(&["a".into()]).unwrap();
        assert!((out[0][0] - 0.6).abs() < 1e-5, "{status}: {out:?}");
        assert_eq!(requests(&seen), 2, "{status}");
    }
}

#[test]
fn a_bulk_embed_survives_a_dropped_connection() {
    let (url, seen) = scripted(vec![("DROP", ""), ("200 OK", ONE_ROW)]);
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    e.embed_documents(&["a".into()]).unwrap();
    assert_eq!(requests(&seen), 2);
}

#[test]
fn a_bulk_embed_that_stays_unavailable_gives_up_with_todays_error() {
    let (url, seen) = scripted(vec![UNAVAILABLE]);
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let err = format!("{:#}", e.embed_documents(&["a".into()]).unwrap_err());
    assert!(
        err.contains(&format!(
            "{url} answered 503 Service Unavailable to /v1/embeddings"
        )),
        "{err}"
    );
    assert_eq!(
        requests(&seen),
        rhebok::contexts::embedding::BULK_ATTEMPTS as usize
    );
}

#[test]
fn a_permanent_refusal_is_asked_once() {
    for status in [
        "400 Bad Request",
        "401 Unauthorized",
        "403 Forbidden",
        "404 Not Found",
        "500 Internal Server Error",
    ] {
        let (url, seen) = scripted(vec![(status, r#"{"error":"nope"}"#), ("200 OK", ONE_ROW)]);
        let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
        assert!(e.embed_documents(&["a".into()]).is_err());
        assert_eq!(requests(&seen), 1, "{status}");
    }
}

#[test]
fn an_answer_that_does_not_decode_is_asked_once() {
    for body in [
        r#"{"data":[]}"#,
        r#"{"data":[{"index":0,"embedding":[1.0]}]}"#,
        r#"{"data":[{"index":3,"embedding":[1.0,0.0]}]}"#,
    ] {
        let (url, seen) = scripted(vec![("200 OK", body), ("200 OK", ONE_ROW)]);
        let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
        assert!(e.embed_documents(&["a".into()]).is_err());
        assert_eq!(requests(&seen), 1, "{body}");
    }
}

#[test]
fn a_query_is_asked_once_even_when_the_answer_is_transient() {
    let (url, seen) = scripted(vec![UNAVAILABLE, ("200 OK", ONE_ROW)]);
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    assert!(e.embed_query("q").is_err());
    assert_eq!(requests(&seen), 1);
}

#[test]
fn a_warm_is_asked_once_even_when_the_answer_is_transient() {
    let (url, seen) = scripted(vec![UNAVAILABLE, ("200 OK", ONE_ROW)]);
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    e.warm().unwrap();
    assert_eq!(requests(&seen), 1);
}

#[test]
fn a_timeout_is_not_transient() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let held: Vec<_> = listener.incoming().collect();
        drop(held);
    });
    let e = OpenAiEmbedder::new(&cfg(), &remote(&url));
    let err = e.embed_query("q").unwrap_err();
    assert!(!rhebok::contexts::embedding::transient(&err), "{err:#}");
}
