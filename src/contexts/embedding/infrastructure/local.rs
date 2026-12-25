use crate::contexts::embedding::local_model::protocol::{
    self, Kind, Request, Response, PROTOCOL_VERSION,
};
use crate::contexts::embedding::local_model::{files, socket};
use crate::contexts::embedding::{self, local, ollama, onnx, spawn_detached, Embedder};
use crate::shared::domain::config::{self, Config, EmbedConfig};
use crate::shared::infrastructure::index_paths::{IndexPaths, EMBED_LOAD_MARKER};
use anyhow::{anyhow, bail, Context, Result};
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const LOADING_NOTE: &str =
    "rhebok: local embedding model is loading \u{2014} this prompt got no context";
pub const LOAD_FAILED_PREFIX: &str = "rhebok: the local embedding model failed to load \u{2014} ";
pub const MODEL_FILES_MISSING_NOTE: &str = "rhebok: local embedding model files are missing \u{2014} run rhebok install --embed-backend local";
pub const GONE_AFTER_READY: &str =
    "the local embed process answered once it had loaded, then went away before this request; see db.log";

const QUERY_LIMIT: Duration = Duration::from_secs(4);
const DOCUMENT_LIMIT: Duration = Duration::from_secs(120);
const READY_POLL: Duration = Duration::from_millis(100);
const EXIT_LIMIT: Duration = Duration::from_millis(250);
const MAX_REPLY_BYTES: u64 = 64 * 1024 * 1024;

type Spawner = Box<dyn Fn() -> Result<Option<u32>> + Send + Sync>;

#[derive(Debug)]
pub struct EmbedServerStarting {
    pub pid: Option<u32>,
}

impl std::fmt::Display for EmbedServerStarting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.pid {
            Some(pid) => write!(
                f,
                "the local embed process was not running; started it as pid {pid}, and it answers once its model has loaded"
            ),
            None => f.write_str(
                "the local embed process is starting; it answers once its model has loaded",
            ),
        }
    }
}

impl std::error::Error for EmbedServerStarting {}

#[derive(Debug)]
pub struct LocalTimedOut {
    pub limit: Duration,
}

impl std::fmt::Display for LocalTimedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the local embed process did not answer within {:.1}s",
            self.limit.as_secs_f64()
        )
    }
}

impl std::error::Error for LocalTimedOut {}

#[derive(Debug)]
pub struct ModelFilesMissing;

impl std::fmt::Display for ModelFilesMissing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "the local embedding model files are missing \u{2014} run rhebok install --embed-backend local",
        )
    }
}

impl std::error::Error for ModelFilesMissing {}

#[derive(Debug)]
pub struct EmbedServerFailed {
    pub reason: String,
}

impl std::fmt::Display for EmbedServerFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the local embed process failed to load its model: {}",
            self.reason
        )
    }
}

impl std::error::Error for EmbedServerFailed {}

pub fn load_failed_note(reason: &str) -> String {
    format!("{LOAD_FAILED_PREFIX}{reason}; see db.log")
}

pub fn failed_to_load(e: &anyhow::Error) -> Option<String> {
    let in_chain = |chain: anyhow::Chain| {
        chain
            .filter_map(|cause| cause.downcast_ref::<EmbedServerFailed>())
            .map(|failed| failed.reason.clone())
            .next()
    };
    in_chain(e.chain()).or_else(|| {
        e.chain()
            .filter_map(|cause| cause.downcast_ref::<embedding::EmbedUnavailable>())
            .find_map(|wrapped| in_chain(wrapped.0.chain()))
    })
}

pub fn starting(e: &anyhow::Error) -> bool {
    embedding::any_cause(e, |cause| cause.is::<EmbedServerStarting>())
}

pub fn files_missing(e: &anyhow::Error) -> bool {
    embedding::any_cause(e, |cause| cause.is::<ModelFilesMissing>())
}

pub(crate) fn start_server(log: &Path) -> Result<Option<u32>> {
    if !files::all_present(&files::model_dir()) {
        return Err(ModelFilesMissing.into());
    }
    match local::spawn_embed_server(log)? {
        Some(pid) => Ok(Some(pid)),
        None => match failure_of_the_current_start(log) {
            Some(reason) => Err(EmbedServerFailed { reason }.into()),
            None => Ok(None),
        },
    }
}

fn failure_of_the_current_start(log: &Path) -> Option<String> {
    let failure = socket::load_failure_path();
    let failed_at = std::fs::metadata(&failure).ok()?.modified().ok()?;
    let started_at = std::fs::metadata(IndexPaths::beside(log).embed_load_marker())
        .ok()?
        .modified()
        .ok()?;
    let fresh = failed_at
        .elapsed()
        .is_ok_and(|age| age < local::EMBED_START_WINDOW);
    if !fresh {
        return None;
    }
    failure_not_older_than(Some(started_at))
}

pub const STATS_PEEK_LIMIT: Duration = Duration::from_millis(250);

pub fn unresolved_load_failure() -> Option<String> {
    let started_at = std::fs::metadata(eload_path())
        .ok()
        .and_then(|m| m.modified().ok());
    failure_not_older_than(started_at)
}

fn eload_path() -> PathBuf {
    IndexPaths::of(Config::db_path()).embed_load_marker()
}

fn failure_not_older_than(started_at: Option<std::time::SystemTime>) -> Option<String> {
    let failure = socket::load_failure_path();
    let failed_at = std::fs::metadata(&failure).ok()?.modified().ok()?;
    if started_at.is_some_and(|started| failed_at < started) {
        return None;
    }
    let reason = std::fs::read_to_string(&failure).ok()?;
    Some(reason.trim().to_string())
}

enum Reach {
    Answered(Response),
    NoServer,
}

struct Deadline<'a> {
    stream: &'a UnixStream,
    until: Instant,
}

impl Deadline<'_> {
    fn open(stream: &UnixStream, limit: Duration) -> io::Result<Deadline<'_>> {
        stream.set_nonblocking(true)?;
        Ok(Deadline {
            stream,
            until: Instant::now() + limit,
        })
    }

    fn wait(&self, events: libc::c_short) -> io::Result<()> {
        loop {
            let left = self.until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ErrorKind::TimedOut.into());
            }
            let mut fds = libc::pollfd {
                fd: self.stream.as_raw_fd(),
                events,
                revents: 0,
            };
            let millis = left.as_millis().clamp(1, i32::MAX as u128) as i32;
            match unsafe { libc::poll(&mut fds, 1, millis) } {
                0 => {}
                ready if ready > 0 => return Ok(()),
                _ => {
                    let error = io::Error::last_os_error();
                    if error.kind() != ErrorKind::Interrupted {
                        return Err(error);
                    }
                }
            }
        }
    }
}

impl Read for Deadline<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let mut stream = self.stream;
            match stream.read(buf) {
                Err(e) if e.kind() == ErrorKind::WouldBlock => self.wait(libc::POLLIN)?,
                outcome => return outcome,
            }
        }
    }
}

impl Write for Deadline<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        loop {
            let mut stream = self.stream;
            match stream.write(buf) {
                Err(e) if e.kind() == ErrorKind::WouldBlock => self.wait(libc::POLLOUT)?,
                outcome => return outcome,
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn request_line(kind: Kind, texts: &[String]) -> Result<Vec<u8>> {
    let request = Request {
        v: PROTOCOL_VERSION,
        kind,
        texts: texts.to_vec(),
    };
    let mut line = serde_json::to_vec(&request)?;
    line.push(b'\n');
    Ok(line)
}

pub struct LocalEmbedder {
    model: String,
    dims: usize,
    batch: usize,
    socket: PathBuf,
    spawn: Spawner,
    ready_limit: Option<Duration>,
}

impl LocalEmbedder {
    pub fn new(cfg: &EmbedConfig) -> LocalEmbedder {
        let log = IndexPaths::of(Config::db_path()).log();
        let spawn = Box::new(move || start_server(&log));
        LocalEmbedder::with_parts(cfg, socket::socket_path(), spawn)
    }

    pub fn with_parts(cfg: &EmbedConfig, socket: PathBuf, spawn: Spawner) -> LocalEmbedder {
        LocalEmbedder {
            model: cfg.model.clone(),
            dims: cfg.dimensions,
            batch: cfg.batch.max(1),
            socket,
            spawn,
            ready_limit: Some(embedding::CLI_READY_LIMIT),
        }
    }

    pub fn failing_fast(self) -> LocalEmbedder {
        LocalEmbedder {
            ready_limit: None,
            ..self
        }
    }

    pub fn running_stats(&self, limit: Duration) -> Option<protocol::Stats> {
        match self.exchange(Kind::Stats, &[], limit) {
            Ok(Reach::Answered(response)) => response.stats,
            _ => None,
        }
    }

    pub fn wait_ready(&self, limit: Duration) -> Result<()> {
        let begun = Instant::now();
        let mut started = false;
        let mut last_failure: Option<anyhow::Error> = None;
        loop {
            let left = limit.saturating_sub(begun.elapsed());
            if left.is_zero() {
                let gave_up = format!(
                    "the local embed process did not answer within {:.1}s",
                    limit.as_secs_f64()
                );
                return Err(match last_failure {
                    Some(e) => e.context(gave_up),
                    None => anyhow!(gave_up),
                });
            }
            match self.exchange(Kind::Stats, &[], left) {
                Ok(Reach::Answered(response)) => {
                    return self.checked(response, begun + limit).map(|_| ());
                }
                Ok(Reach::NoServer) if !started => {
                    started = true;
                    (self.spawn)().with_context(|| self.start_failure())?;
                }
                Ok(Reach::NoServer) => {}
                Err(e) if embedding::timed_out(&e) => {}
                Err(e) => last_failure = Some(e),
            }
            std::thread::sleep(READY_POLL.min(limit.saturating_sub(begun.elapsed())));
        }
    }

    fn embed(&self, kind: Kind, texts: &[String], limit: Duration) -> Result<Vec<Vec<f32>>> {
        let response = self.answer(kind, texts, limit)?;
        let raw = response
            .vectors
            .context("the local embed process answered without vectors")?;
        embedding::decode_vectors(raw, texts.len(), self.dims)
    }

    fn answer(&self, kind: Kind, texts: &[String], limit: Duration) -> Result<Response> {
        let until = Instant::now() + limit;
        if let Reach::Answered(response) = self.exchange(kind, texts, limit)? {
            return self.checked(response, until);
        }
        let Some(ready_limit) = self.ready_limit else {
            return Err(self.start());
        };
        self.wait_ready(ready_limit)?;
        let until = Instant::now() + limit;
        match self.exchange(kind, texts, limit)? {
            Reach::Answered(response) => self.checked(response, until),
            Reach::NoServer => Err(anyhow!(GONE_AFTER_READY)),
        }
    }

    fn start(&self) -> anyhow::Error {
        match (self.spawn)() {
            Ok(pid) => EmbedServerStarting { pid }.into(),
            Err(e) => e.context(self.start_failure()),
        }
    }

    fn start_failure(&self) -> String {
        format!(
            "could not start the local embed process for {}",
            self.socket.display()
        )
    }

    fn checked(&self, response: Response, until: Instant) -> Result<Response> {
        if response.v > PROTOCOL_VERSION {
            bail!(
                "the local embed process speaks protocol {} and this rhebok speaks protocol {PROTOCOL_VERSION}",
                response.v
            );
        }
        if response.model != self.model {
            let left = until.saturating_duration_since(Instant::now());
            if !left.is_zero() {
                let _ = self.exchange(Kind::Exit, &[], left.min(EXIT_LIMIT));
            }
            bail!(
                "the embed process was serving {}; it has been asked to exit and the next request starts one for {}",
                response.model,
                self.model
            );
        }
        if let Some(error) = response.error {
            bail!("the local embed process failed: {error}");
        }
        Ok(response)
    }

    fn connect(&self) -> Result<Option<UnixStream>> {
        match UnixStream::connect(&self.socket) {
            Ok(stream) => Ok(Some(stream)),
            Err(e) if matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::NotFound) => {
                Ok(None)
            }
            Err(e) => Err(e).with_context(|| {
                format!(
                    "could not connect to the local embed process at {}",
                    self.socket.display()
                )
            }),
        }
    }

    fn exchange(&self, kind: Kind, texts: &[String], limit: Duration) -> Result<Reach> {
        let Some(stream) = self.connect()? else {
            return Ok(Reach::NoServer);
        };
        let line = request_line(kind, texts)?;
        let mut deadline = Deadline::open(&stream, limit).map_err(|e| self.lost(e, limit))?;
        deadline.write_all(&line).map_err(|e| self.lost(e, limit))?;
        let mut reply = String::new();
        BufReader::new(deadline)
            .take(MAX_REPLY_BYTES)
            .read_line(&mut reply)
            .map_err(|e| self.lost(e, limit))?;
        if reply.is_empty() {
            bail!(
                "the local embed process at {} closed the connection without answering",
                self.socket.display()
            );
        }
        let response = serde_json::from_str(reply.trim_end())
            .context("the local embed process answered with a line that is not a response")?;
        Ok(Reach::Answered(response))
    }

    fn lost(&self, e: io::Error, limit: Duration) -> anyhow::Error {
        if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) {
            return LocalTimedOut { limit }.into();
        }
        anyhow::Error::new(e).context(format!(
            "lost the connection to the local embed process at {}",
            self.socket.display()
        ))
    }
}

impl Embedder for LocalEmbedder {
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let mut out = Vec::with_capacity(texts.len());
        for batch in texts.chunks(self.batch) {
            out.extend(self.embed(Kind::Doc, batch, DOCUMENT_LIMIT)?);
        }
        Ok(out)
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>> {
        let mut vectors = self.embed(Kind::Query, &[text.to_string()], QUERY_LIMIT)?;
        Ok(vectors.remove(0))
    }

    fn warm(&self) -> Result<()> {
        let Some(stream) = self.connect()? else {
            (self.spawn)().with_context(|| self.start_failure())?;
            return Ok(());
        };
        let line = request_line(Kind::Stats, &[])?;
        let _ = Deadline::open(&stream, QUERY_LIMIT).and_then(|mut d| d.write_all(&line));
        Ok(())
    }

    fn model_id(&self) -> String {
        format!(
            "{}@{}+{}",
            self.model,
            self.dims,
            ollama::PrefixScheme::Gemma.tag()
        )
    }

    fn dimensions(&self) -> usize {
        self.dims
    }
}

pub(crate) const EMBED_START_WINDOW: Duration = Duration::from_secs(30);

pub(crate) fn spawn_embed_server(log: &std::path::Path) -> std::io::Result<Option<u32>> {
    spawn_detached(log, EMBED_LOAD_MARKER, &["embed-serve"], EMBED_START_WINDOW)
}

fn idle_text(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3599 => format!("{}m", secs / 60),
        _ => format!("{}h", secs / 3600),
    }
}

pub struct LocalSnapshot {
    pub model_dir: std::path::PathBuf,
    pub files: Result<(), String>,
    pub server: Option<protocol::Stats>,
    pub runtime: Option<std::path::PathBuf>,
    pub load_failure: Option<String>,
    pub socket_too_long: bool,
}

impl LocalSnapshot {
    pub fn read(cfg: &config::Config) -> LocalSnapshot {
        let model_dir = files::model_dir();
        let files = match files::first_problem_by_stat(&model_dir) {
            None => Ok(()),
            Some(problem) => Err(problem.to_string()),
        };
        let socket = socket::socket_path();
        let socket_too_long = !socket::fits(&socket);
        let server = local::LocalEmbedder::with_parts(&cfg.embed, socket, Box::new(|| Ok(None)))
            .running_stats(local::STATS_PEEK_LIMIT);
        let load_failure = match server {
            Some(_) => None,
            None => local::unresolved_load_failure(),
        };
        LocalSnapshot {
            model_dir,
            files,
            server,
            runtime: onnx::locate_runtime(cfg.pdf.ort_dylib_path.as_deref()),
            load_failure,
            socket_too_long,
        }
    }

    pub fn process_line(&self) -> String {
        process_line(
            &self.server,
            &self.load_failure,
            &self.files,
            &self.runtime,
            self.socket_too_long,
        )
    }
}

pub fn process_line(
    server: &Option<protocol::Stats>,
    load_failure: &Option<String>,
    files: &Result<(), String>,
    runtime: &Option<std::path::PathBuf>,
    socket_too_long: bool,
) -> String {
    match (server, load_failure, files) {
        (Some(s), _, _) => format!(
            "process {}, {} MB, idle {}",
            s.pid,
            s.rss_bytes / (1024 * 1024),
            idle_text(s.idle_secs)
        ),
        (None, Some(reason), _) => {
            format!("the embed process failed to load the model \u{2014} {reason}")
        }
        (None, None, _) if socket_too_long => format!(
            "process cannot start \u{2014} {}",
            socket::SOCKET_PATH_TOO_LONG
        ),
        (None, None, Err(_)) => "process not running \u{2014} it cannot start until \
             the model files are in place"
            .to_string(),
        (None, None, Ok(())) if runtime.is_none() => onnx::PROCESS_NEEDS_RUNTIME.to_string(),
        (None, None, Ok(())) => {
            "process not running \u{2014} it starts with the next prompt".to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contexts::embedding::local_model::model::{LocalModel, NATIVE_DIMS};
    use crate::contexts::embedding::local_model::server::{serve, ExitReason, ServeOptions};
    use crate::shared::domain::config::EmbedBackend;
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::thread::JoinHandle;

    const GEMMA: &str = crate::contexts::embedding::choice::GEMMA.model;

    struct FakeModel;

    impl LocalModel for FakeModel {
        fn embed_one(&mut self, _prefixed: &str) -> anyhow::Result<Vec<f32>> {
            Ok((0..NATIVE_DIMS).map(|i| 1.0 + i as f32).collect())
        }
    }

    fn short_dir() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("r")
            .tempdir_in("/tmp")
            .unwrap()
    }

    fn config() -> EmbedConfig {
        let mut cfg = crate::shared::domain::config::Config::default().embed;
        cfg.backend = EmbedBackend::Local;
        cfg.model = GEMMA.to_string();
        cfg.dimensions = 512;
        cfg
    }

    fn serve_at(path: &Path, model_id: &str) -> JoinHandle<anyhow::Result<ExitReason>> {
        let listener = UnixListener::bind(path).unwrap();
        let opts = ServeOptions {
            model_id: model_id.to_string(),
            idle: Duration::from_secs(30),
        };
        std::thread::spawn(move || serve(listener, Box::new(FakeModel), opts))
    }

    fn stop(path: &Path, handle: JoinHandle<anyhow::Result<ExitReason>>) {
        let mut stream = UnixStream::connect(path).unwrap();
        stream
            .write_all(&request_line(Kind::Exit, &[]).unwrap())
            .unwrap();
        let mut reply = String::new();
        BufReader::new(stream).read_line(&mut reply).unwrap();
        assert_eq!(handle.join().unwrap().unwrap(), ExitReason::Asked);
    }

    fn answer_once(path: &Path, reply: &'static str) -> JoinHandle<()> {
        let listener = UnixListener::bind(path).unwrap();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            let mut stream = stream;
            stream.write_all(reply.as_bytes()).unwrap();
            stream.write_all(b"\n").unwrap();
        })
    }

    fn socket_nobody_listens_on(dir: &Path) -> PathBuf {
        for attempt in 0..20 {
            let path = dir.join(format!("s{attempt}"));
            drop(UnixListener::bind(&path).unwrap());
            let probe = UnixStream::connect(&path);
            if probe.is_err_and(|e| e.kind() == ErrorKind::ConnectionRefused) {
                return path;
            }
        }
        panic!("every stale socket was kept listening by a child that inherited it");
    }

    fn counting_spawner(pid: Option<u32>) -> (Arc<AtomicUsize>, Spawner) {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let spawn = Box::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(pid)
        });
        (calls, spawn)
    }

    fn embedder_at(path: PathBuf) -> (Arc<AtomicUsize>, LocalEmbedder) {
        let (calls, spawn) = counting_spawner(Some(4242));
        (calls, LocalEmbedder::with_parts(&config(), path, spawn))
    }

    #[test]
    fn a_query_comes_back_fitted_to_the_configured_dimensions() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let server = serve_at(&path, GEMMA);
        let (calls, embedder) = embedder_at(path.clone());
        let vector = embedder.embed_query("hello").unwrap();
        assert_eq!(vector.len(), 512);
        let norm: f32 = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-5, "{norm}");
        assert!(
            vector[0] < vector[511],
            "the prefix of the native vector is kept"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        stop(&path, server);
    }

    #[test]
    fn documents_are_embedded_in_batches_and_every_one_comes_back() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let server = serve_at(&path, GEMMA);
        let mut cfg = config();
        cfg.batch = 2;
        let (_, spawn) = counting_spawner(None);
        let embedder = LocalEmbedder::with_parts(&cfg, path.clone(), spawn);
        let texts: Vec<String> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|t| t.to_string())
            .collect();
        let vectors = embedder.embed_documents(&texts).unwrap();
        assert_eq!(vectors.len(), 5);
        assert!(vectors.iter().all(|v| v.len() == 512));
        let Reach::Answered(stats) = embedder.exchange(Kind::Stats, &[], QUERY_LIMIT).unwrap()
        else {
            panic!("the server stopped answering");
        };
        assert_eq!(stats.stats.unwrap().served, 3);
        stop(&path, server);
    }

    fn hook_embedder_at(path: PathBuf) -> (Arc<AtomicUsize>, LocalEmbedder) {
        let (calls, embedder) = embedder_at(path);
        (calls, embedder.failing_fast())
    }

    type LateServer = Arc<std::sync::Mutex<Option<JoinHandle<anyhow::Result<ExitReason>>>>>;

    fn spawner_serving_after(
        path: PathBuf,
        delay: Duration,
    ) -> (Arc<AtomicUsize>, LateServer, Spawner) {
        let calls = Arc::new(AtomicUsize::new(0));
        let server = Arc::new(std::sync::Mutex::new(None));
        let (counter, slot) = (calls.clone(), server.clone());
        let spawn = Box::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
            let late = path.clone();
            let handle = std::thread::spawn(move || {
                std::thread::sleep(delay);
                serve_at(&late, GEMMA).join().unwrap()
            });
            *slot.lock().unwrap() = Some(handle);
            Ok(Some(4242))
        });
        (calls, server, spawn)
    }

    #[test]
    fn a_caller_that_is_not_the_hook_starts_the_server_and_gets_its_answer_once_it_is_up() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let (calls, server, spawn) =
            spawner_serving_after(path.clone(), Duration::from_millis(300));
        let embedder = LocalEmbedder::with_parts(&config(), path.clone(), spawn);
        let begun = Instant::now();
        let vector = embedder.embed_query("hello").unwrap();
        assert_eq!(vector.len(), 512);
        assert!(begun.elapsed() >= Duration::from_millis(300));
        let vectors = embedder.embed_documents(&["note".to_string()]).unwrap();
        assert_eq!(vectors.len(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        stop(&path, server.lock().unwrap().take().unwrap());
    }

    #[test]
    fn documents_from_a_caller_that_is_not_the_hook_wait_for_the_server_too() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let (calls, server, spawn) =
            spawner_serving_after(path.clone(), Duration::from_millis(200));
        let embedder = LocalEmbedder::with_parts(&config(), path.clone(), spawn);
        let vectors = embedder
            .embed_documents(&["a".to_string(), "b".to_string()])
            .unwrap();
        assert_eq!(vectors.len(), 2);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        stop(&path, server.lock().unwrap().take().unwrap());
    }

    #[test]
    fn the_prompt_hook_starts_the_server_and_returns_at_once_even_when_it_would_come_up() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let (calls, server, spawn) =
            spawner_serving_after(path.clone(), Duration::from_millis(300));
        let embedder = LocalEmbedder::with_parts(&config(), path.clone(), spawn).failing_fast();
        let begun = Instant::now();
        let e = embedder.embed_query("hello").unwrap_err();
        assert!(
            begun.elapsed() < Duration::from_millis(250),
            "{:?}",
            begun.elapsed()
        );
        assert!(starting(&e), "{e:#}");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let handle = server.lock().unwrap().take().unwrap();
        while UnixStream::connect(&path).is_err() {
            std::thread::sleep(Duration::from_millis(20));
        }
        stop(&path, handle);
    }

    #[test]
    fn a_caller_that_is_not_the_hook_gives_up_at_its_ready_limit_and_names_it() {
        let dir = short_dir();
        let (calls, embedder) = embedder_at(dir.path().join("s"));
        let embedder = LocalEmbedder {
            ready_limit: Some(Duration::from_millis(300)),
            ..embedder
        };
        let e = embedder.embed_query("hello").unwrap_err();
        assert!(
            format!("{e:#}").contains("did not answer within 0.3s"),
            "{e:#}"
        );
        assert!(!starting(&e), "{e:#}");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn wait_ready_keeps_waiting_through_a_connection_closed_without_an_answer() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let listener = UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (dropped, _) = listener.accept().unwrap();
            drop(dropped);
            let opts = ServeOptions {
                model_id: GEMMA.to_string(),
                idle: Duration::from_secs(30),
            };
            serve(listener, Box::new(FakeModel), opts)
        });
        let (calls, embedder) = embedder_at(path.clone());
        embedder.wait_ready(Duration::from_secs(5)).unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        stop(&path, server);
    }

    #[test]
    fn refused_connection_starts_a_server() {
        let dir = short_dir();
        let path = socket_nobody_listens_on(dir.path());
        let (calls, embedder) = hook_embedder_at(path);
        let e = embedder.embed_query("hello").unwrap_err();
        assert_eq!(calls.load(Ordering::SeqCst), 1, "{e:#}");
        assert!(starting(&e), "{e:#}");
        let typed = e.downcast_ref::<EmbedServerStarting>().unwrap();
        assert_eq!(typed.pid, Some(4242));
    }

    #[test]
    fn a_missing_socket_file_starts_a_server() {
        let dir = short_dir();
        let (calls, embedder) = hook_embedder_at(dir.path().join("s"));
        let e = embedder.embed_documents(&["note".to_string()]).unwrap_err();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(starting(&e), "{e:#}");
    }

    #[test]
    fn a_failed_spawn_is_a_plain_error() {
        let dir = short_dir();
        let spawn = Box::new(|| Err(std::io::Error::other("no binary").into()));
        let embedder = LocalEmbedder::with_parts(&config(), dir.path().join("s"), spawn);
        let e = embedder.embed_query("hello").unwrap_err();
        assert!(!starting(&e));
        assert!(format!("{e:#}").contains("no binary"), "{e:#}");
    }

    #[test]
    fn a_socket_that_cannot_be_opened_is_named_and_starts_nothing() {
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let dir = short_dir();
        let path = dir.path().join("s");
        let _listener = UnixListener::bind(&path).unwrap();
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o000))
            .unwrap();
        let (calls, embedder) = embedder_at(path.clone());
        let e = embedder.embed_query("hello").unwrap_err();
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(!starting(&e));
        assert!(format!("{e:#}").contains(path.to_str().unwrap()), "{e:#}");
    }

    #[test]
    fn a_silent_server_times_out_within_the_query_budget() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let _listener = UnixListener::bind(&path).unwrap();
        let (calls, embedder) = embedder_at(path);
        let begun = Instant::now();
        let e = embedder.embed_query("hello").unwrap_err();
        let elapsed = begun.elapsed();
        assert!(elapsed < Duration::from_millis(4500), "{elapsed:?}");
        assert!(elapsed >= Duration::from_millis(3900), "{elapsed:?}");
        assert!(crate::contexts::embedding::timed_out(&e), "{e:#}");
        assert!(!starting(&e));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn an_error_that_is_not_a_timeout_is_not_reported_as_one() {
        assert!(!crate::contexts::embedding::timed_out(&anyhow::Error::new(
            EmbedServerStarting { pid: None }
        )));
        assert!(crate::contexts::embedding::timed_out(
            &anyhow::Error::new(LocalTimedOut {
                limit: Duration::from_secs(4)
            })
            .context("while embedding")
        ));
    }

    #[test]
    fn a_typed_cause_is_found_through_the_retrievers_embed_wrapper() {
        let wrapped = |inner: anyhow::Error| {
            anyhow::Error::new(crate::contexts::embedding::EmbedUnavailable(inner))
        };
        assert!(starting(&wrapped(EmbedServerStarting { pid: None }.into())));
        assert!(files_missing(&wrapped(ModelFilesMissing.into())));
        assert!(crate::contexts::embedding::timed_out(&wrapped(
            LocalTimedOut { limit: QUERY_LIMIT }.into()
        )));
        assert!(!starting(&wrapped(ModelFilesMissing.into())));
        assert!(!files_missing(&wrapped(
            EmbedServerStarting { pid: None }.into()
        )));
    }

    #[test]
    fn a_server_with_another_model_is_refused_and_asked_to_exit() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let server = serve_at(&path, "other");
        let (calls, embedder) = embedder_at(path);
        let e = embedder.embed_query("hello").unwrap_err();
        assert_eq!(
            e.to_string(),
            format!(
                "the embed process was serving other; it has been asked to exit and the next request starts one for {GEMMA}"
            )
        );
        assert_eq!(server.join().unwrap().unwrap(), ExitReason::Asked);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_mismatch_whose_exit_is_never_answered_stays_within_the_query_budget() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let listener = UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || {
            let (query, _) = listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&query).read_line(&mut request).unwrap();
            std::thread::sleep(Duration::from_millis(3700));
            let mut query = query;
            query
                .write_all(b"{\"v\":1,\"model\":\"other\",\"vectors\":[[1.0]]}\n")
                .unwrap();
            let held = listener.accept();
            std::thread::sleep(Duration::from_secs(10));
            drop(held);
        });
        let (_, embedder) = embedder_at(path);
        let begun = Instant::now();
        let e = embedder.embed_query("hello").unwrap_err();
        let elapsed = begun.elapsed();
        assert!(e.to_string().contains("serving other"), "{e:#}");
        assert!(elapsed < Duration::from_millis(4500), "{elapsed:?}");
    }

    #[test]
    fn a_document_mismatch_waits_only_briefly_for_an_exit_that_is_never_answered() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let listener = UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || {
            let (query, _) = listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&query).read_line(&mut request).unwrap();
            let mut query = query;
            query
                .write_all(b"{\"v\":1,\"model\":\"other\",\"vectors\":[[1.0]]}\n")
                .unwrap();
            let held = listener.accept();
            std::thread::sleep(Duration::from_secs(10));
            drop(held);
        });
        let (_, embedder) = embedder_at(path);
        let begun = Instant::now();
        let e = embedder.embed_documents(&["note".to_string()]).unwrap_err();
        let elapsed = begun.elapsed();
        assert!(e.to_string().contains("serving other"), "{e:#}");
        assert!(elapsed < Duration::from_secs(1), "{elapsed:?}");
    }

    #[test]
    fn an_error_from_the_server_is_returned_with_its_text() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let server = answer_once(
            &path,
            r#"{"v":1,"model":"embeddinggemma-2:270m-bf16-text","error":"embedding failed: the model panicked"}"#,
        );
        let (_, embedder) = embedder_at(path);
        let e = embedder.embed_query("hello").unwrap_err();
        assert!(
            format!("{e:#}").contains("embedding failed: the model panicked"),
            "{e:#}"
        );
        server.join().unwrap();
    }

    #[test]
    fn a_newer_protocol_is_refused_naming_both_versions() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let server = answer_once(
            &path,
            r#"{"v":7,"model":"embeddinggemma-2:270m-bf16-text","vectors":[[1.0]]}"#,
        );
        let (_, embedder) = embedder_at(path);
        let message = format!("{:#}", embedder.embed_query("hello").unwrap_err());
        assert!(message.contains("protocol 7"), "{message}");
        assert!(
            message.contains(&format!("protocol {PROTOCOL_VERSION}")),
            "{message}"
        );
        server.join().unwrap();
    }

    #[test]
    fn warm_never_waits() {
        let dir = short_dir();
        let (calls, embedder) = embedder_at(dir.path().join("s"));
        let begun = Instant::now();
        embedder.warm().unwrap();
        assert!(begun.elapsed() < Duration::from_millis(50));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn warm_against_a_live_server_starts_nothing() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let server = serve_at(&path, GEMMA);
        let (calls, embedder) = embedder_at(path.clone());
        embedder.warm().unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        stop(&path, server);
    }

    #[test]
    fn running_stats_reads_a_live_server_and_starts_nothing_without_one() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let (calls, embedder) = embedder_at(path.clone());
        assert!(embedder.running_stats(STATS_PEEK_LIMIT).is_none());
        let server = serve_at(&path, GEMMA);
        let stats = embedder
            .running_stats(Duration::from_secs(2))
            .expect("a live server answers");
        assert_eq!(stats.pid, std::process::id());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        stop(&path, server);
    }

    #[test]
    fn wait_ready_returns_once_a_server_answers() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let (calls, embedder) = embedder_at(path.clone());
        let late = path.clone();
        let server = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            serve_at(&late, GEMMA)
        });
        let begun = Instant::now();
        embedder.wait_ready(Duration::from_secs(5)).unwrap();
        assert!(begun.elapsed() >= Duration::from_millis(300));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        stop(&path, server.join().unwrap());
    }

    #[test]
    fn wait_ready_gives_up_at_its_limit_and_names_it() {
        let dir = short_dir();
        let (_, embedder) = embedder_at(dir.path().join("s"));
        let begun = Instant::now();
        let e = embedder.wait_ready(Duration::from_millis(400)).unwrap_err();
        let elapsed = begun.elapsed();
        assert!(elapsed >= Duration::from_millis(400), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
        assert!(format!("{e:#}").contains("0.4s"), "{e:#}");
    }

    #[test]
    fn the_model_and_width_are_the_configured_ones() {
        let (_, embedder) = embedder_at(PathBuf::from("/tmp/unused.sock"));
        assert_eq!(embedder.model_id(), format!("{GEMMA}@512+gemma"));
        assert_eq!(embedder.dimensions(), 512);
    }

    #[test]
    fn an_index_stamped_by_ollama_opens_under_the_local_backend() {
        let (_, embedder) = embedder_at(PathBuf::from("/tmp/unused.sock"));
        let mut ollama = config();
        ollama.backend = EmbedBackend::Ollama;
        assert_eq!(
            embedder.model_id(),
            crate::contexts::embedding::OllamaEmbedder::new(&ollama).model_id()
        );
    }

    fn refusal(cfg: &EmbedConfig) -> String {
        match crate::contexts::embedding::for_config(cfg) {
            Ok(_) => panic!("for_config accepted the configuration"),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn for_config_refuses_local_with_a_remote_endpoint() {
        let mut cfg = config();
        cfg.remote = Some(crate::shared::infrastructure::env_file::RemoteEmbed {
            url: "http://example.test".into(),
            model: "m".into(),
            token: None,
        });
        assert_eq!(
            refusal(&cfg),
            crate::contexts::embedding::LOCAL_REMOTE_CONFLICT
        );
    }

    #[test]
    #[cfg(feature = "local-embed")]
    fn for_config_refuses_local_with_a_model_other_than_gemma() {
        let mut cfg = config();
        cfg.model = crate::contexts::embedding::choice::QWEN3.model.to_string();
        assert_eq!(refusal(&cfg), crate::contexts::embedding::LOCAL_GEMMA_ONLY);
    }

    #[test]
    #[cfg(feature = "local-embed")]
    fn for_config_refuses_local_with_a_prefix_scheme_other_than_gemmas() {
        let mut cfg = config();
        cfg.prefix_scheme = Some("plain".to_string());
        assert_eq!(
            refusal(&cfg),
            crate::contexts::embedding::LOCAL_PREFIX_SCHEME
        );
        let mut prompt_hook = config();
        prompt_hook.prefix_scheme = Some("qwen3".to_string());
        match crate::contexts::embedding::for_prompt_hook(&prompt_hook) {
            Ok(_) => panic!("for_prompt_hook accepted the configuration"),
            Err(e) => assert_eq!(
                e.to_string(),
                crate::contexts::embedding::LOCAL_PREFIX_SCHEME
            ),
        }
    }

    #[test]
    #[cfg(feature = "local-embed")]
    fn the_local_refusals_are_checked_in_order_on_any_platform() {
        use crate::contexts::embedding::{LOCAL_GEMMA_ONLY, LOCAL_PREFIX_SCHEME};
        let refused = crate::contexts::embedding::infrastructure::choose_backend::local_refusal;
        assert_eq!(refused(&config()), None);
        let mut gemma_named = config();
        gemma_named.prefix_scheme = Some("gemma".to_string());
        assert_eq!(refused(&gemma_named), None);
        let mut plain = config();
        plain.prefix_scheme = Some("plain".to_string());
        assert_eq!(refused(&plain), Some(LOCAL_PREFIX_SCHEME));
        let mut qwen = config();
        qwen.model = crate::contexts::embedding::choice::QWEN3.model.to_string();
        assert_eq!(refused(&qwen), Some(LOCAL_GEMMA_ONLY));
    }

    #[test]
    #[cfg(feature = "local-embed")]
    fn for_config_routes_the_local_backend_to_the_embed_process() {
        let embedder = crate::contexts::embedding::for_config(&config()).unwrap();
        assert_eq!(embedder.model_id(), format!("{GEMMA}@512+gemma"));
        assert_eq!(embedder.dimensions(), 512);
    }

    #[test]
    #[cfg(not(feature = "local-embed"))]
    fn for_config_refuses_local_in_a_build_without_it() {
        assert_eq!(
            refusal(&config()),
            crate::contexts::embedding::NO_LOCAL_EMBED_BUILD
        );
    }
}
