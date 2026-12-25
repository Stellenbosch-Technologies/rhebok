use rhebok::contexts::embedding::local_model::files::{
    download_from, download_within, verify_against, FileSpec, FilesProblem,
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn sha_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn spec(remote: &'static str, local: &'static str, bytes: &[u8]) -> FileSpec {
    FileSpec {
        remote,
        local,
        sha256: leak(sha_hex(bytes)),
        bytes: bytes.len() as u64,
    }
}

fn serve(routes: Vec<(String, Vec<u8>)>) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    let routes: HashMap<String, Vec<u8>> = routes.into_iter().collect();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut received = Vec::new();
            let mut buf = [0u8; 4096];
            while !received.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => received.extend_from_slice(&buf[..n]),
                }
            }
            counter.fetch_add(1, Ordering::SeqCst);
            let head = String::from_utf8_lossy(&received);
            let path = head
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("")
                .to_string();
            let resp = match routes.get(&path) {
                Some(body) => {
                    let mut r = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .into_bytes();
                    r.extend_from_slice(body);
                    r
                }
                None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_vec(),
            };
            let _ = stream.write_all(&resp);
        }
    });
    (format!("http://{addr}"), hits)
}

fn route(remote: &str, body: &[u8]) -> (String, Vec<u8>) {
    (
        format!(
            "/{}/resolve/{}/{}",
            rhebok::contexts::embedding::local_model::files::REPO,
            rhebok::contexts::embedding::local_model::files::REVISION,
            remote
        ),
        body.to_vec(),
    )
}

fn three() -> ([FileSpec; 3], Vec<(String, Vec<u8>)>) {
    let specs = [
        spec("onnx/model.onnx", "model.onnx", b"graph"),
        spec(
            "onnx/model.onnx_data",
            "model.onnx_data",
            b"weights-weights",
        ),
        spec("tokenizer.json", "tokenizer.json", b"{\"tok\":1}"),
    ];
    let routes = vec![
        route("onnx/model.onnx", b"graph"),
        route("onnx/model.onnx_data", b"weights-weights"),
        route("tokenizer.json", b"{\"tok\":1}"),
    ];
    (specs, routes)
}

fn dir_in(tmp: &tempfile::TempDir) -> std::path::PathBuf {
    tmp.path().join("models").join("embeddinggemma-2")
}

#[test]
fn downloaded_files_land_in_the_model_dir_and_verify() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = dir_in(&tmp);
    let (specs, routes) = three();
    let (base, _) = serve(routes);
    let mut seen = Vec::new();
    download_from(&base, &dir, &specs, &mut |name, got, _| {
        seen.push((name.to_string(), got))
    })
    .unwrap();
    assert_eq!(std::fs::read(dir.join("model.onnx")).unwrap(), b"graph");
    assert_eq!(
        std::fs::read(dir.join("model.onnx_data")).unwrap(),
        b"weights-weights"
    );
    assert!(seen.iter().any(|(n, g)| n == "model.onnx_data" && *g == 15));
    assert!(!Path::new(&format!("{}.partial", dir.display()))
        .join("model.onnx")
        .exists());
    verify_against(&dir, &specs).unwrap();
}

#[test]
fn a_file_with_the_wrong_hash_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = dir_in(&tmp);
    let specs = [
        spec("onnx/model.onnx", "model.onnx", b"abd"),
        spec("onnx/model.onnx_data", "model.onnx_data", b"x"),
        spec("tokenizer.json", "tokenizer.json", b"y"),
    ];
    let (base, _) = serve(vec![
        route("onnx/model.onnx", b"abc"),
        route("onnx/model.onnx_data", b"x"),
        route("tokenizer.json", b"y"),
    ]);
    let err = download_from(&base, &dir, &specs, &mut |_, _, _| {}).unwrap_err();
    assert!(format!("{err:#}").contains("model.onnx"));
    assert!(!dir.join("model.onnx").exists());
    assert!(!partial_of(&dir).join("model.onnx").exists());
}

fn partial_of(dir: &Path) -> std::path::PathBuf {
    std::path::PathBuf::from(format!("{}.partial", dir.display()))
}

#[test]
fn a_server_that_answers_an_error_status_fails_naming_the_file_and_leaves_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = dir_in(&tmp);
    let (specs, mut routes) = three();
    routes.retain(|(path, _)| !path.ends_with("tokenizer.json"));
    let (base, _) = serve(routes);
    let err = download_from(&base, &dir, &specs, &mut |_, _, _| {}).unwrap_err();
    let message = format!("{err:#}");
    assert!(
        message.contains("tokenizer.json") && message.contains("404"),
        "{message}"
    );
    assert!(!dir.join("tokenizer.json").exists());
    assert!(!partial_of(&dir).join("tokenizer.json").exists());
}

#[test]
fn a_partial_file_that_already_verifies_is_moved_into_place_not_fetched() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = dir_in(&tmp);
    let (specs, routes) = three();
    let (base, hits) = serve(routes);
    std::fs::create_dir_all(partial_of(&dir)).unwrap();
    std::fs::write(partial_of(&dir).join("model.onnx_data"), b"weights-weights").unwrap();
    download_from(&base, &dir, &specs, &mut |_, _, _| {}).unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    verify_against(&dir, &specs).unwrap();
    assert!(!partial_of(&dir).exists());
}

#[test]
fn a_partial_file_that_does_not_verify_is_fetched_again() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = dir_in(&tmp);
    let (specs, routes) = three();
    let (base, hits) = serve(routes);
    std::fs::create_dir_all(partial_of(&dir)).unwrap();
    std::fs::write(partial_of(&dir).join("model.onnx_data"), b"weights-").unwrap();
    download_from(&base, &dir, &specs, &mut |_, _, _| {}).unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 3);
    verify_against(&dir, &specs).unwrap();
}

fn serve_slowly(body: &'static [u8], pause: std::time::Duration, every: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let _ = stream.set_nodelay(true);
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            for chunk in body.chunks(every) {
                if stream
                    .write_all(chunk)
                    .and_then(|_| stream.flush())
                    .is_err()
                {
                    break;
                }
                std::thread::sleep(pause);
            }
        }
    });
    format!("http://{addr}")
}

fn one_file(body: &[u8]) -> [FileSpec; 1] {
    [spec("tokenizer.json", "tokenizer.json", body)]
}

#[test]
fn a_download_that_stalls_past_the_limit_fails_and_leaves_no_partial_file() {
    const BODY: &[u8] = b"0123456789";
    let tmp = tempfile::tempdir().unwrap();
    let dir = dir_in(&tmp);
    let base = serve_slowly(BODY, std::time::Duration::from_secs(4), 4);
    let started = std::time::Instant::now();
    let err = download_within(
        &base,
        &dir,
        &one_file(BODY),
        std::time::Duration::from_secs(1),
        &mut |_, _, _| {},
    )
    .unwrap_err();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(4),
        "the stall limit did not fire: {:?}",
        started.elapsed()
    );
    assert!(format!("{err:#}").contains("tokenizer.json"), "{err:#}");
    assert!(!partial_of(&dir).join("tokenizer.json").exists());
    assert!(!dir.join("tokenizer.json").exists());
}

#[test]
fn a_slow_download_that_keeps_moving_is_not_cut_off_by_the_stall_limit() {
    const BODY: &[u8] = b"0123456789";
    let tmp = tempfile::tempdir().unwrap();
    let dir = dir_in(&tmp);
    let base = serve_slowly(BODY, std::time::Duration::from_millis(400), 2);
    let started = std::time::Instant::now();
    download_within(
        &base,
        &dir,
        &one_file(BODY),
        std::time::Duration::from_secs(1),
        &mut |_, _, _| {},
    )
    .unwrap();
    assert!(
        started.elapsed() > std::time::Duration::from_millis(1200),
        "the body arrived faster than the stall limit, so this proves nothing: {:?}",
        started.elapsed()
    );
    assert_eq!(std::fs::read(dir.join("tokenizer.json")).unwrap(), BODY);
}

#[test]
fn verify_reports_a_missing_file_by_name() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = dir_in(&tmp);
    std::fs::create_dir_all(&dir).unwrap();
    let (specs, _) = three();
    std::fs::write(dir.join("model.onnx"), b"graph").unwrap();
    match verify_against(&dir, &specs) {
        Err(FilesProblem::Missing(name)) => assert_eq!(name, "model.onnx_data"),
        other => panic!("expected Missing, got {other:?}"),
    }
    let message = verify_against(&dir, &specs).unwrap_err().to_string();
    assert!(message.ends_with("run rhebok install --embed-backend local"));
}

#[test]
fn verify_notices_a_file_edited_after_the_stamp() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = dir_in(&tmp);
    std::fs::create_dir_all(&dir).unwrap();
    let (specs, _) = three();
    std::fs::write(dir.join("model.onnx"), b"graph").unwrap();
    std::fs::write(dir.join("model.onnx_data"), b"weights-weights").unwrap();
    std::fs::write(dir.join("tokenizer.json"), b"{\"tok\":1}").unwrap();
    verify_against(&dir, &specs).unwrap();
    assert!(dir.join("verified").exists());

    let path = dir.join("model.onnx_data");
    let before = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::fs::write(&path, b"weights-weighTs").unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(before + std::time::Duration::from_secs(5))
        .unwrap();
    drop(file);
    match verify_against(&dir, &specs) {
        Err(FilesProblem::Mismatch(name)) => assert_eq!(name, "model.onnx_data"),
        other => panic!("expected Mismatch, got {other:?}"),
    }
}

#[test]
fn a_file_that_already_verifies_is_not_fetched_again() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = dir_in(&tmp);
    let (specs, routes) = three();
    let (base, hits) = serve(routes);
    download_from(&base, &dir, &specs, &mut |_, _, _| {}).unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 3);
    download_from(&base, &dir, &specs, &mut |_, _, _| {}).unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 3);

    std::fs::remove_file(dir.join("tokenizer.json")).unwrap();
    download_from(&base, &dir, &specs, &mut |_, _, _| {}).unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 4);
    verify_against(&dir, &specs).unwrap();
}
