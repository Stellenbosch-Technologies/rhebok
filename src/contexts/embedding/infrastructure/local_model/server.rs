use crate::contexts::embedding::local_model::model::LocalModel;
use crate::contexts::embedding::local_model::protocol::{
    Kind, Request, Response, Stats, PROTOCOL_VERSION,
};
use crate::contexts::embedding::ollama::PrefixScheme;
use anyhow::{Context, Result};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_LINE_BYTES: u64 = 32 * 1024 * 1024;

pub struct ServeOptions {
    pub model_id: String,
    pub idle: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitReason {
    Idle,
    Asked,
}

struct Counters {
    served: u64,
    last_request: Instant,
}

pub fn serve(
    listener: UnixListener,
    model: Box<dyn LocalModel>,
    opts: ServeOptions,
) -> Result<ExitReason> {
    listener
        .set_nonblocking(true)
        .context("could not make the embed socket pollable")?;
    let model = Mutex::new(model);
    let mut counters = Counters {
        served: 0,
        last_request: Instant::now(),
    };
    loop {
        let wait_ms = if opts.idle.is_zero() {
            -1
        } else {
            let remaining = opts.idle.saturating_sub(counters.last_request.elapsed());
            if remaining.is_zero() {
                return Ok(ExitReason::Idle);
            }
            remaining.as_millis().min(i32::MAX as u128 - 1) as i32 + 1
        };
        wait_readable(&listener, wait_ms)?;
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(reason) = handle(stream, &model, &opts, &mut counters) {
                    return Ok(reason);
                }
                if opts.idle.is_zero() {
                    return Ok(ExitReason::Idle);
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
            Err(e) => return Err(e).context("the embed socket stopped accepting"),
        }
    }
}

fn wait_readable(listener: &UnixListener, timeout_ms: i32) -> Result<()> {
    let mut fds = libc::pollfd {
        fd: listener.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let result = unsafe { libc::poll(&mut fds, 1, timeout_ms) };
    if result < 0 {
        let error = std::io::Error::last_os_error();
        if error.kind() != ErrorKind::Interrupted {
            return Err(error).context("could not wait on the embed socket");
        }
    }
    Ok(())
}

fn handle(
    stream: UnixStream,
    model: &Mutex<Box<dyn LocalModel>>,
    opts: &ServeOptions,
    counters: &mut Counters,
) -> Option<ExitReason> {
    if stream.set_nonblocking(false).is_err()
        || stream.set_read_timeout(Some(CONNECTION_TIMEOUT)).is_err()
        || stream.set_write_timeout(Some(CONNECTION_TIMEOUT)).is_err()
    {
        return None;
    }
    let (response, exit) = match read_request(&stream) {
        Ok(request) => answer(request, model, opts, counters),
        Err(message) => (Response::failure(&opts.model_id, message), false),
    };
    let mut line = serde_json::to_vec(&response).unwrap_or_default();
    line.push(b'\n');
    let mut stream = stream;
    let _ = stream.write_all(&line).and_then(|_| stream.flush());
    exit.then_some(ExitReason::Asked)
}

fn read_request(stream: &UnixStream) -> std::result::Result<Request, String> {
    let mut line = String::new();
    BufReader::new(stream.take(MAX_LINE_BYTES))
        .read_line(&mut line)
        .map_err(|e| format!("could not read the request: {e}"))?;
    serde_json::from_str(line.trim_end()).map_err(|e| format!("malformed request: {e}"))
}

fn answer(
    request: Request,
    model: &Mutex<Box<dyn LocalModel>>,
    opts: &ServeOptions,
    counters: &mut Counters,
) -> (Response, bool) {
    if request.v != PROTOCOL_VERSION {
        let message = format!(
            "protocol {} is not supported; this server speaks protocol {PROTOCOL_VERSION}",
            request.v
        );
        return (Response::failure(&opts.model_id, message), false);
    }
    match request.kind {
        Kind::Exit => (Response::vectors(&opts.model_id, Vec::new()), true),
        Kind::Stats => {
            let stats = Stats {
                pid: std::process::id(),
                rss_bytes: rss_bytes(),
                idle_secs: counters.last_request.elapsed().as_secs(),
                served: counters.served,
            };
            (Response::stats(&opts.model_id, stats), false)
        }
        Kind::Query | Kind::Doc => {
            let scheme = PrefixScheme::Gemma;
            let prefixed: Vec<String> = request
                .texts
                .iter()
                .map(|t| match request.kind {
                    Kind::Query => scheme.query(t),
                    _ => scheme.doc(t),
                })
                .collect();
            let outcome = embed_all(model, &prefixed);
            counters.last_request = Instant::now();
            match outcome {
                Ok(vectors) => {
                    counters.served += 1;
                    (Response::vectors(&opts.model_id, vectors), false)
                }
                Err(message) => (Response::failure(&opts.model_id, message), false),
            }
        }
    }
}

fn embed_all(
    model: &Mutex<Box<dyn LocalModel>>,
    prefixed: &[String],
) -> std::result::Result<Vec<Vec<f32>>, String> {
    if prefixed.is_empty() {
        return Ok(Vec::new());
    }
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let mut guard = model
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        prefixed
            .iter()
            .map(|text| guard.embed_one(text))
            .collect::<Result<Vec<_>>>()
    }));
    match outcome {
        Ok(Ok(vectors)) => Ok(vectors),
        Ok(Err(e)) => Err(format!("embedding failed: {e:#}")),
        Err(_) => Err("embedding failed: the model panicked".to_string()),
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn rss_bytes() -> u64 {
    let mut info: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
    let written = unsafe {
        libc::proc_pidinfo(
            libc::getpid(),
            libc::PROC_PIDTASKINFO,
            0,
            &mut info as *mut libc::proc_taskinfo as *mut libc::c_void,
            size,
        )
    };
    if written == size {
        info.pti_resident_size
    } else {
        0
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn rss_bytes() -> u64 {
    let pages = std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|text| text.split_whitespace().nth(1)?.parse::<u64>().ok())
        .unwrap_or(0);
    pages * unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contexts::embedding::local_model::model::NATIVE_DIMS;
    use std::sync::{Arc, Mutex as StdMutex};
    use std::thread::JoinHandle;

    struct FakeModel {
        seen: Arc<StdMutex<Vec<String>>>,
        panic_on: Option<&'static str>,
    }

    impl LocalModel for FakeModel {
        fn embed_one(&mut self, prefixed: &str) -> Result<Vec<f32>> {
            if self.panic_on.is_some_and(|p| prefixed.contains(p)) {
                panic!("boom");
            }
            self.seen.lock().unwrap().push(prefixed.to_string());
            Ok(vec![0.5; NATIVE_DIMS])
        }
    }

    struct Harness {
        _dir: tempfile::TempDir,
        path: std::path::PathBuf,
        seen: Arc<StdMutex<Vec<String>>>,
        handle: JoinHandle<Result<ExitReason>>,
    }

    fn start(idle: Duration, panic_on: Option<&'static str>) -> Harness {
        let dir = tempfile::Builder::new()
            .prefix("r")
            .tempdir_in("/tmp")
            .unwrap();
        let path = dir.path().join("s.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let model = FakeModel {
            seen: seen.clone(),
            panic_on,
        };
        let opts = ServeOptions {
            model_id: "fake-model".to_string(),
            idle,
        };
        let handle = std::thread::spawn(move || serve(listener, Box::new(model), opts));
        Harness {
            _dir: dir,
            path,
            seen,
            handle,
        }
    }

    fn send_raw(h: &Harness, line: &str) -> Response {
        let mut stream = UnixStream::connect(&h.path).unwrap();
        stream.write_all(line.as_bytes()).unwrap();
        stream.write_all(b"\n").unwrap();
        let mut reply = String::new();
        BufReader::new(stream).read_line(&mut reply).unwrap();
        serde_json::from_str(&reply).unwrap()
    }

    fn send(h: &Harness, kind: Kind, texts: &[&str]) -> Response {
        let request = Request {
            v: PROTOCOL_VERSION,
            kind,
            texts: texts.iter().map(|t| t.to_string()).collect(),
        };
        send_raw(h, &serde_json::to_string(&request).unwrap())
    }

    fn finish(h: Harness) -> ExitReason {
        send(&h, Kind::Exit, &[]);
        h.handle.join().unwrap().unwrap()
    }

    #[test]
    fn a_query_is_embedded_with_the_query_prefix() {
        let h = start(Duration::from_secs(30), None);
        let resp = send(&h, Kind::Query, &["hello"]);
        assert_eq!(resp.vectors.as_ref().unwrap()[0].len(), NATIVE_DIMS);
        assert_eq!(
            *h.seen.lock().unwrap(),
            vec!["task: search result | query: hello".to_string()]
        );
        finish(h);
    }

    #[test]
    fn a_doc_is_embedded_with_the_document_prefix() {
        let h = start(Duration::from_secs(30), None);
        let resp = send(&h, Kind::Doc, &["note", "second"]);
        assert_eq!(resp.vectors.unwrap().len(), 2);
        assert_eq!(
            *h.seen.lock().unwrap(),
            vec![
                "title: none | text: note".to_string(),
                "title: none | text: second".to_string()
            ]
        );
        finish(h);
    }

    #[test]
    fn every_response_names_the_model() {
        let h = start(Duration::from_secs(30), None);
        assert_eq!(send(&h, Kind::Query, &["a"]).model, "fake-model");
        assert_eq!(send(&h, Kind::Stats, &[]).model, "fake-model");
        assert_eq!(send_raw(&h, "not json").model, "fake-model");
        finish(h);
    }

    #[test]
    fn a_malformed_line_gets_an_error_and_the_server_keeps_serving() {
        let h = start(Duration::from_secs(30), None);
        let bad = send_raw(&h, "{nope");
        assert!(bad.error.unwrap().contains("malformed"));
        let good = send(&h, Kind::Query, &["still here"]);
        assert!(good.error.is_none());
        assert!(good.vectors.is_some());
        finish(h);
    }

    #[test]
    fn a_newer_protocol_version_is_refused_by_name() {
        let h = start(Duration::from_secs(30), None);
        let resp = send_raw(&h, r#"{"v":2,"kind":"query","texts":["x"]}"#);
        assert!(resp.error.unwrap().contains("protocol 2"));
        assert!(resp.vectors.is_none());
        assert!(h.seen.lock().unwrap().is_empty());
        finish(h);
    }

    #[test]
    fn no_texts_means_no_inference() {
        let h = start(Duration::from_secs(30), None);
        let resp = send(&h, Kind::Doc, &[]);
        assert_eq!(resp.vectors, Some(vec![]));
        assert!(h.seen.lock().unwrap().is_empty());
        finish(h);
    }

    #[test]
    fn the_server_exits_after_the_idle_limit() {
        let begun = Instant::now();
        let h = start(Duration::from_millis(200), None);
        assert_eq!(h.handle.join().unwrap().unwrap(), ExitReason::Idle);
        let elapsed = begun.elapsed();
        assert!(elapsed >= Duration::from_millis(200), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(1), "{elapsed:?}");
    }

    #[test]
    fn a_request_resets_the_idle_clock() {
        let h = start(Duration::from_millis(400), None);
        let begun = Instant::now();
        std::thread::sleep(Duration::from_millis(250));
        send(&h, Kind::Query, &["still in use"]);
        send(&h, Kind::Doc, &[]);
        assert_eq!(h.handle.join().unwrap().unwrap(), ExitReason::Idle);
        assert!(begun.elapsed() >= Duration::from_millis(650));
    }

    #[test]
    fn stats_probes_and_bad_requests_alone_do_not_keep_the_server_alive() {
        let begun = Instant::now();
        let h = start(Duration::from_millis(400), None);
        let path = h.path.clone();
        let stats = serde_json::to_string(&Request {
            v: PROTOCOL_VERSION,
            kind: Kind::Stats,
            texts: Vec::new(),
        })
        .unwrap();
        let prober = std::thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(2);
            let mut answered = 0;
            while Instant::now() < until {
                for line in [stats.as_str(), "{nope", ""] {
                    let Ok(mut stream) = UnixStream::connect(&path) else {
                        return answered;
                    };
                    let _ = stream.write_all(line.as_bytes());
                    let _ = stream.write_all(b"\n");
                    let mut reply = String::new();
                    if BufReader::new(stream).read_line(&mut reply).is_ok() && !reply.is_empty() {
                        answered += 1;
                    }
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            answered
        });
        assert_eq!(h.handle.join().unwrap().unwrap(), ExitReason::Idle);
        let elapsed = begun.elapsed();
        assert!(prober.join().unwrap() > 0, "no probe was answered");
        assert!(elapsed >= Duration::from_millis(400), "{elapsed:?}");
        assert!(elapsed < Duration::from_millis(1500), "{elapsed:?}");
    }

    #[test]
    fn rss_is_current_resident_memory_not_the_peak() {
        let h = start(Duration::from_secs(30), None);
        let size = 512 * 1024 * 1024;
        let ballast = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            )
        };
        assert_ne!(ballast, libc::MAP_FAILED);
        unsafe { std::ptr::write_bytes(ballast as *mut u8, 1, size) };
        let high = send(&h, Kind::Stats, &[]).stats.unwrap().rss_bytes;
        unsafe { libc::munmap(ballast, size) };
        let low = send(&h, Kind::Stats, &[]).stats.unwrap().rss_bytes;
        assert!(high >= 256 * 1024 * 1024, "{high}");
        assert!(low + 128 * 1024 * 1024 < high, "{low} vs {high}");
        finish(h);
    }

    #[test]
    fn a_zero_idle_limit_exits_after_the_first_request() {
        let h = start(Duration::ZERO, None);
        send(&h, Kind::Query, &["once"]);
        assert_eq!(h.handle.join().unwrap().unwrap(), ExitReason::Idle);
    }

    #[test]
    fn exit_is_answered_then_the_server_returns() {
        let h = start(Duration::from_secs(30), None);
        let resp = send(&h, Kind::Exit, &[]);
        assert!(resp.error.is_none());
        assert_eq!(h.handle.join().unwrap().unwrap(), ExitReason::Asked);
    }

    #[test]
    fn stats_count_served_requests() {
        let h = start(Duration::from_secs(30), None);
        send(&h, Kind::Query, &["a"]);
        send(&h, Kind::Doc, &["b", "c"]);
        send_raw(&h, "garbage");
        let stats = send(&h, Kind::Stats, &[]).stats.unwrap();
        assert_eq!(stats.served, 2);
        assert_eq!(stats.pid, std::process::id());
        assert!(stats.rss_bytes > 0);
        finish(h);
    }

    #[test]
    fn a_panic_in_the_model_is_answered_as_an_error_and_the_server_keeps_serving() {
        let h = start(Duration::from_secs(30), Some("explode"));
        let bad = send(&h, Kind::Query, &["explode"]);
        assert!(bad.error.unwrap().contains("panicked"));
        let good = send(&h, Kind::Query, &["fine"]);
        assert!(good.vectors.is_some());
        finish(h);
    }
}
