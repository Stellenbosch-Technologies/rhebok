use rhebok::contexts::embedding::choice::{GEMMA, QWEN3};
use rhebok::contexts::embedding::local_model::files::FileSpec;
use rhebok::contexts::embedding::source::ModelSource;
use rhebok::contexts::installation::install::{InstallReport, STARTER_CONFIG};
use rhebok::contexts::installation::local;
use rhebok::shared::domain::config::{Config, EmbedBackend};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const UNREACHABLE: &str = "http://127.0.0.1:1";
const EXISTING_CONFIG: &str = "sources = []\n\n[embed]\nollama_url = \"http://127.0.0.1:1\"\nmodel = \"embeddinggemma-2:270m-bf16-text\"\ndimensions = 512\n\n[hook]\nthreshold = 0.82\n\n[mcp]\nthreshold = 0.68\n";
const DEFAULT_MODEL_CONFIG: &str = "sources = []\n\n[embed]\nollama_url = \"http://127.0.0.1:1\"\n";

struct Scratch {
    dir: tempfile::TempDir,
}

impl Scratch {
    fn new() -> Scratch {
        let dir = tempfile::Builder::new()
            .prefix("r")
            .tempdir_in("/tmp")
            .unwrap();
        for sub in ["home", "data", "cfg", "link", "codex"] {
            std::fs::create_dir_all(dir.path().join(sub)).unwrap();
        }
        std::fs::write(dir.path().join("cfg/config.toml"), EXISTING_CONFIG).unwrap();
        Scratch { dir }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn data(&self) -> PathBuf {
        self.path().join("data")
    }

    fn config(&self) -> PathBuf {
        self.path().join("cfg/config.toml")
    }

    fn install(&self, extra: &[&str]) -> Output {
        self.install_with_env(extra, &[])
    }

    fn install_with_env(&self, extra: &[&str], vars: &[(&str, &str)]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rhebok"));
        command
            .arg("install")
            .args(extra)
            .env("HOME", self.path().join("home"))
            .env("RHEBOK_DB", self.data().join("db"))
            .env("RHEBOK_CONFIG", self.config())
            .env("RHEBOK_LINK_DIR", self.path().join("link"))
            .env("RHEBOK_NO_MODIFY_PATH", "1")
            .env("CODEX_HOME", self.path().join("codex"))
            .env("XDG_CONFIG_HOME", self.path().join("home/.config"))
            .env("PATH", "/usr/bin:/bin")
            .env("ORT_DYLIB_PATH", "/nonexistent")
            .env_remove("RHEBOK_EMBED_URL")
            .env_remove("RHEBOK_EMBED_MODEL")
            .env_remove("RHEBOK_EMBED_TOKEN")
            .stdin(std::process::Stdio::null());
        command.envs(vars.iter().copied());
        command.output().unwrap()
    }

    fn assert_nothing_was_touched(&self) {
        assert!(!self.data().join("models").exists(), "models dir was made");
        assert_eq!(
            std::fs::read_to_string(self.config()).unwrap(),
            EXISTING_CONFIG,
            "config changed"
        );
        let left: Vec<_> = std::fs::read_dir(self.data()).unwrap().collect();
        assert!(left.is_empty(), "the data root gained {left:?}");
        let linked: Vec<_> = std::fs::read_dir(self.path().join("link"))
            .unwrap()
            .collect();
        assert!(linked.is_empty(), "the link dir gained {linked:?}");
        assert!(!self.path().join("cfg/config.toml.bak").exists());
    }
}

fn short_socket() -> PathBuf {
    PathBuf::from("/tmp/r/db.embed.sock")
}

fn long_socket() -> PathBuf {
    PathBuf::from("/tmp")
        .join("d".repeat(rhebok::contexts::embedding::local_model::socket::MAX_SOCKET_PATH))
        .join("db.embed.sock")
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[cfg(feature = "local-embed")]
#[test]
fn install_local_without_onnx_runtime_stops_before_downloading() {
    let s = Scratch::new();
    let out = s.install(&["--embed-backend", "local", "--yes"]);
    assert!(!out.status.success(), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(
        err.contains(rhebok::contexts::embedding::onnx::RUNTIME_INSTALL),
        "{err}"
    );
    assert!(err.contains(local::RUNTIME_NEEDED), "{err}");
    s.assert_nothing_was_touched();
}

#[cfg(feature = "local-embed")]
#[test]
fn install_local_refuses_a_broken_remote_endpoint_before_anything() {
    let s = Scratch::new();
    let out = s.install_with_env(
        &["--embed-backend", "local", "--yes"],
        &[("RHEBOK_EMBED_URL", UNREACHABLE)],
    );
    assert!(!out.status.success(), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(
        err.contains(rhebok::contexts::embedding::LOCAL_REMOTE_CONFLICT),
        "{err}"
    );
    assert!(!err.contains("onnxruntime"), "{err}");
    s.assert_nothing_was_touched();
}

#[test]
fn install_local_refuses_a_qwen3_model() {
    let s = Scratch::new();
    let out = s.install(&[
        "--embed-backend",
        "local",
        "--embed-model",
        "qwen3",
        "--yes",
    ]);
    assert!(!out.status.success(), "{}", stderr(&out));
    let err = stderr(&out);
    if cfg!(feature = "local-embed") {
        assert!(err.contains(local::GEMMA_ONLY), "{err}");
        assert!(
            !err.contains("onnxruntime"),
            "the model is refused first: {err}"
        );
    }
    s.assert_nothing_was_touched();
}

#[test]
fn an_unknown_backend_is_refused_by_the_parser() {
    let s = Scratch::new();
    let out = s.install(&["--embed-backend", "cuda", "--yes"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("cuda"), "{}", stderr(&out));
    s.assert_nothing_was_touched();
}

fn no_runtime_needed() -> anyhow::Result<()> {
    panic!("the runtime must not be checked after an earlier refusal")
}

#[test]
fn the_checks_refuse_in_order_and_name_the_fix() {
    if !cfg!(feature = "local-embed") {
        return;
    }
    let qwen = ModelSource::Preset(&QWEN3);
    let gemma = ModelSource::Preset(&GEMMA);
    let endpoint = ModelSource::Endpoint("http://localhost:1234".into());

    for asked in [
        &qwen,
        &endpoint,
        &ModelSource::Ollama("nomic-embed-text".into()),
    ] {
        let err = local::check(false, Some(asked), &short_socket(), no_runtime_needed).unwrap_err();
        assert_eq!(err.to_string(), local::GEMMA_ONLY, "{asked:?}");
    }

    let err = local::check(true, Some(&gemma), &short_socket(), no_runtime_needed).unwrap_err();
    assert_eq!(
        err.to_string(),
        rhebok::contexts::embedding::LOCAL_REMOTE_CONFLICT
    );

    let err = local::check(false, Some(&gemma), &long_socket(), || {
        panic!("the runtime is not checked once the socket path is refused")
    })
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        rhebok::contexts::embedding::local_model::socket::SOCKET_PATH_TOO_LONG
    );

    let err = local::check(false, Some(&gemma), &short_socket(), || {
        anyhow::bail!("dlopen failed")
    })
    .unwrap_err();
    assert_eq!(err.to_string(), local::RUNTIME_NEEDED);
    assert!(format!("{err:#}").contains("dlopen failed"), "{err:#}");

    local::check(false, Some(&gemma), &short_socket(), || Ok(())).unwrap();
    local::check(false, None, &short_socket(), || Ok(())).unwrap();
}

fn sha_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn spec(remote: &'static str, local: &'static str, bytes: &[u8]) -> FileSpec {
    FileSpec {
        remote,
        local,
        sha256: Box::leak(sha_hex(bytes).into_boxed_str()),
        bytes: bytes.len() as u64,
    }
}

fn serve_files(routes: Vec<(String, Vec<u8>)>) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    let routes: Arc<HashMap<String, Vec<u8>>> = Arc::new(routes.into_iter().collect());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let routes = routes.clone();
            let counter = counter.clone();
            std::thread::spawn(move || answer(stream, &routes, &counter));
        }
    });
    (format!("http://{addr}"), hits)
}

fn answer(
    mut stream: std::net::TcpStream,
    routes: &HashMap<String, Vec<u8>>,
    counter: &AtomicUsize,
) {
    let mut received = Vec::new();
    let mut buf = [0u8; 4096];
    while !received.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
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
    match routes.get(&path) {
        Some(body) => {
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            for chunk in body.chunks(1 << 20) {
                if stream.write_all(chunk).is_err() {
                    return;
                }
            }
        }
        None => {
            let _ = stream.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
    }
}

fn route(remote: &str, body: Vec<u8>) -> (String, Vec<u8>) {
    (
        format!(
            "/{}/resolve/{}/{}",
            rhebok::contexts::embedding::local_model::files::REPO,
            rhebok::contexts::embedding::local_model::files::REVISION,
            remote
        ),
        body,
    )
}

fn progress_lines(out: &[u8], name: &str) -> Vec<String> {
    String::from_utf8_lossy(out)
        .lines()
        .filter(|l| l.starts_with(&format!("{name} ")))
        .map(str::to_string)
        .collect()
}

#[test]
fn fetching_the_model_shows_progress_verifies_and_skips_a_second_time() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("models/embeddinggemma-2");
    let weights: Vec<u8> = (0..25_000_000u32).map(|i| (i % 251) as u8).collect();
    let specs = [
        spec("onnx/model.onnx", "model.onnx", b"graph"),
        spec("onnx/model.onnx_data", "model.onnx_data", &weights),
        spec("tokenizer.json", "tokenizer.json", &[7u8; 20_000]),
    ];
    let (base, hits) = serve_files(vec![
        route("onnx/model.onnx", b"graph".to_vec()),
        route("onnx/model.onnx_data", weights.clone()),
        route("tokenizer.json", vec![7u8; 20_000]),
    ]);

    let mut out = Vec::new();
    let line = local::fetch_model(&base, &dir, &specs, &mut out).unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 3);
    assert!(line.contains("downloaded"), "{line}");
    let weights_lines = progress_lines(&out, "model.onnx_data");
    assert!(
        weights_lines.len() >= 3 && weights_lines.len() <= 11,
        "{weights_lines:?}"
    );
    assert_eq!(weights_lines.last().unwrap(), "model.onnx_data 25 / 25 MB");
    assert!(
        weights_lines
            .iter()
            .all(|l| l.ends_with(" / 25 MB") && l.split(' ').count() == 5),
        "{weights_lines:?}"
    );
    assert_eq!(
        progress_lines(&out, "tokenizer.json").last().unwrap(),
        "tokenizer.json 20 / 20 KB"
    );
    assert_eq!(
        progress_lines(&out, "model.onnx").last().unwrap(),
        "model.onnx 5 / 5 bytes"
    );
    rhebok::contexts::embedding::local_model::files::verify_against(&dir, &specs).unwrap();

    let mut again = Vec::new();
    let line = local::fetch_model(&base, &dir, &specs, &mut again).unwrap();
    assert_eq!(
        hits.load(Ordering::SeqCst),
        3,
        "a verified set is not fetched"
    );
    assert!(line.contains("already"), "{line}");
    assert!(again.is_empty(), "{}", String::from_utf8_lossy(&again));
}

#[test]
fn a_fetch_that_cannot_verify_is_an_error_and_leaves_no_model() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("models/embeddinggemma-2");
    let specs = [
        spec("onnx/model.onnx", "model.onnx", b"graph"),
        spec("onnx/model.onnx_data", "model.onnx_data", b"weights"),
        spec("tokenizer.json", "tokenizer.json", b"tok"),
    ];
    let (base, _) = serve_files(vec![
        route("onnx/model.onnx", b"graph".to_vec()),
        route("onnx/model.onnx_data", b"WEIGHTS".to_vec()),
        route("tokenizer.json", b"tok".to_vec()),
    ]);
    let err = local::fetch_model(&base, &dir, &specs, &mut Vec::new()).unwrap_err();
    assert!(format!("{err:#}").contains("model.onnx_data"), "{err:#}");
    assert!(!dir.join("model.onnx_data").exists());
}

#[test]
fn progress_lines_pick_a_unit_from_the_total() {
    assert_eq!(
        local::progress_line("model.onnx_data", 412_000_000, Some(1_084_170_240)),
        "model.onnx_data 412 / 1084 MB"
    );
    assert_eq!(
        local::progress_line("tokenizer.json", 32_170_510, Some(32_170_510)),
        "tokenizer.json 32 / 32 MB"
    );
    assert_eq!(
        local::progress_line("model.onnx", 421_421, Some(421_421)),
        "model.onnx 421 / 421 KB"
    );
    assert_eq!(
        local::progress_line("model.onnx", 0, Some(421_421)),
        "model.onnx 0 / 421 KB"
    );
    assert_eq!(
        local::progress_line("model.onnx_data", 412_000_000, None),
        "model.onnx_data 412 MB"
    );
}

fn write_starter(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, STARTER_CONFIG).unwrap();
}

#[cfg(feature = "local-embed")]
fn write_gemma_starter(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("{STARTER_CONFIG}{}", GEMMA.starter_block())).unwrap();
}

#[cfg(feature = "local-embed")]
#[test]
fn the_local_config_is_exactly_the_gemma_preset_plus_the_backend() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.toml");
    write_gemma_starter(&path);
    let mut r = InstallReport::default();
    assert!(local::write_config(&path, &mut r));
    let cfg = Config::load_from(&path);
    assert_eq!(cfg.embed.backend, EmbedBackend::Local);
    assert_eq!(cfg.embed.model, GEMMA.model);
    assert_eq!(cfg.embed.dimensions, GEMMA.dimensions);
    assert_eq!(cfg.embed.dimensions, 512);
    assert_eq!(cfg.hook.threshold, GEMMA.hook_threshold as f32);
    assert_eq!(cfg.mcp.threshold, GEMMA.mcp_threshold as f32);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with(STARTER_CONFIG), "{text}");
    assert!(
        rhebok::contexts::settings::check::check(&text).is_empty(),
        "{:?}",
        rhebok::contexts::settings::check::check(&text)
    );
    assert!(
        r.lines.iter().any(|l| l.starts_with("embed:")
            && l.contains("local")
            && l.contains("hook gate 0.82")),
        "{:?}",
        r.lines
    );
    assert!(
        !r.warnings.iter().any(|w| w.contains("--reindex")),
        "a first install has no index: {:?}",
        r.warnings
    );

    let preset = tmp.path().join("preset.toml");
    write_starter(&preset);
    rhebok::contexts::settings::edit::update(&preset, None, &GEMMA.patch()).unwrap();
    let from_preset = Config::load_from(&preset);
    assert_eq!(from_preset.embed.model, cfg.embed.model);
    assert_eq!(from_preset.embed.dimensions, cfg.embed.dimensions);
    assert_eq!(from_preset.hook.threshold, cfg.hook.threshold);
    assert_eq!(from_preset.mcp.threshold, cfg.mcp.threshold);
}

#[test]
fn the_local_backend_is_never_written_beside_a_model_it_cannot_run() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.toml");
    write_starter(&path);
    let mut r = InstallReport::default();
    assert!(!local::write_config(&path, &mut r));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), STARTER_CONFIG);
    assert!(
        r.warnings
            .iter()
            .any(|w| w.contains(rhebok::contexts::embedding::LOCAL_GEMMA_ONLY)),
        "{:?}",
        r.warnings
    );
}

#[cfg(feature = "local-embed")]
#[test]
fn an_ollama_gemma_install_keeps_its_gates_and_needs_no_reindex() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.toml");
    std::fs::write(
        &path,
        format!(
            "# my gates\n[embed]\nmodel = \"{}\"\ndimensions = 512\n\n[hook]\nthreshold = 0.8\n\n[mcp]\nthreshold = 0.6\n",
            GEMMA.model
        ),
    )
    .unwrap();
    let mut r = InstallReport::default();
    assert!(local::write_config(&path, &mut r));
    let cfg = Config::load_from(&path);
    assert_eq!(cfg.embed.backend, EmbedBackend::Local);
    assert_eq!(cfg.hook.threshold, 0.8);
    assert_eq!(cfg.mcp.threshold, 0.6);
    assert!(std::fs::read_to_string(&path)
        .unwrap()
        .starts_with("# my gates"));
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[cfg(feature = "local-embed")]
#[test]
fn a_config_already_local_is_not_rewritten() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.toml");
    write_gemma_starter(&path);
    assert!(local::write_config(&path, &mut InstallReport::default()));
    let before = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(rhebok::contexts::settings::edit::backup_path(&path)).unwrap();
    let mut r = InstallReport::default();
    assert!(local::write_config(&path, &mut r));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    assert!(!rhebok::contexts::settings::edit::backup_path(&path).exists());
    assert!(r.lines.iter().any(|l| l.contains("local")), "{:?}", r.lines);
}

#[test]
fn a_config_the_local_backend_cannot_accept_is_reported_not_written() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.toml");
    let text = format!(
        "[embed]\nmodel = \"{}\"\nkeep_alive = \"-1\"\n",
        GEMMA.model
    );
    std::fs::write(&path, &text).unwrap();
    let mut r = InstallReport::default();
    assert!(!local::write_config(&path, &mut r));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    assert!(
        r.warnings.iter().any(|w| w.contains("keep_alive")),
        "{:?}",
        r.warnings
    );
}

#[cfg(feature = "local-embed")]
#[test]
fn ollama_as_the_backend_undoes_local() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.toml");
    write_gemma_starter(&path);
    assert!(local::write_config(&path, &mut InstallReport::default()));
    let mut r = InstallReport::default();
    local::switch_to_ollama(&path, &mut r);
    let cfg = Config::load_from(&path);
    assert_eq!(cfg.embed.backend, EmbedBackend::Ollama);
    assert_eq!(cfg.embed.model, GEMMA.model);
    assert!(
        r.lines.iter().any(|l| l.to_lowercase().contains("ollama")),
        "{:?}",
        r.lines
    );

    let unchanged = std::fs::read_to_string(&path).unwrap();
    let mut r = InstallReport::default();
    local::switch_to_ollama(&path, &mut r);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), unchanged);
    assert!(r.lines.is_empty() && r.warnings.is_empty());
}

fn serve_tags(body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
        }
    });
    format!("http://{addr}")
}

#[test]
fn the_report_says_where_indexing_will_run() {
    use rhebok::shared::domain::config::IndexBackend;
    assert!(local::indexing_line(UNREACHABLE, IndexBackend::Auto).ends_with(local::INDEXES_ON_CPU));

    let with_gemma = serve_tags(r#"{"models":[{"name":"embeddinggemma-2:270m-bf16-text"}]}"#);
    assert_eq!(
        local::indexing_line(&with_gemma, IndexBackend::Auto),
        format!("index:    {}", local::INDEXES_WITH_OLLAMA)
    );
    assert!(local::indexing_line(&with_gemma, IndexBackend::Local).ends_with(local::INDEXES_ON_CPU));

    let with_qwen = serve_tags(r#"{"models":[{"name":"qwen3-embedding:0.6b"}]}"#);
    assert!(local::indexing_line(&with_qwen, IndexBackend::Auto).ends_with(local::INDEXES_ON_CPU));
}

#[test]
fn a_local_backend_asks_ollama_for_no_embedding_model() {
    let mut cfg = Config::default();
    cfg.embed.model = GEMMA.model.into();
    cfg.embed.backend = EmbedBackend::Local;
    let models = rhebok::contexts::installation::ollama::ollama_models(&cfg);
    assert!(
        !models.required.contains(&GEMMA.model.to_string()),
        "{models:?}"
    );

    cfg.embed.backend = EmbedBackend::Ollama;
    let models = rhebok::contexts::installation::ollama::ollama_models(&cfg);
    assert!(
        models.required.contains(&GEMMA.model.to_string()),
        "{models:?}"
    );
}

#[cfg(feature = "local-embed")]
impl Scratch {
    fn embed_setup(&self) -> Output {
        self.embed_setup_with(&[])
    }

    fn embed_setup_with(&self, extra: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rhebok"));
        command
            .arg("embed-setup")
            .args(extra)
            .env("HOME", self.path().join("home"))
            .env("RHEBOK_DB", self.data().join("db"))
            .env("RHEBOK_CONFIG", self.config())
            .env("RHEBOK_LINK_DIR", self.path().join("link"))
            .env("CODEX_HOME", self.path().join("codex"))
            .env("XDG_CONFIG_HOME", self.path().join("home/.config"))
            .env("PATH", "/usr/bin:/bin")
            .env("ORT_DYLIB_PATH", "/nonexistent")
            .env_remove("RHEBOK_EMBED_URL")
            .env_remove("RHEBOK_EMBED_MODEL")
            .env_remove("RHEBOK_EMBED_TOKEN")
            .stdin(std::process::Stdio::null());
        command.output().unwrap()
    }
}

#[cfg(feature = "local-embed")]
#[test]
fn embed_setup_without_onnx_runtime_stops_before_anything_and_names_the_fix() {
    let s = Scratch::new();
    let out = s.embed_setup();
    assert!(!out.status.success(), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(err.contains(local::RUNTIME_NEEDED), "{err}");
    assert!(
        err.contains(rhebok::contexts::embedding::onnx::RUNTIME_INSTALL),
        "{err}"
    );
    s.assert_nothing_was_touched();
    assert!(!s.path().join("home/.claude").exists());
    assert!(!s.path().join("codex/config.toml").exists());
}

fn tiny_model() -> (String, [FileSpec; 3]) {
    let specs = [
        spec("onnx/model.onnx", "model.onnx", b"graph"),
        spec("onnx/model.onnx_data", "model.onnx_data", b"weights"),
        spec("tokenizer.json", "tokenizer.json", b"tok"),
    ];
    let (base, _) = serve_files(vec![
        route("onnx/model.onnx", b"graph".to_vec()),
        route("onnx/model.onnx_data", b"weights".to_vec()),
        route("tokenizer.json", b"tok".to_vec()),
    ]);
    (base, specs)
}

#[cfg(feature = "local-embed")]
#[test]
fn set_up_writes_the_model_files_and_the_local_embed_config_and_nothing_else() {
    if !cfg!(feature = "local-embed") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("cfg/config.toml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, EXISTING_CONFIG).unwrap();
    let models = tmp.path().join("data/models/embeddinggemma-2");
    let (base, specs) = tiny_model();

    let r = local::set_up(
        &path,
        false,
        &short_socket(),
        || Ok(()),
        |out| local::fetch_model(&base, &models, &specs, out),
        &mut Vec::new(),
    )
    .unwrap();
    let cfg = Config::load_from(&path);
    assert_eq!(cfg.embed.backend, EmbedBackend::Local);
    assert_eq!(cfg.embed.model, GEMMA.model);
    assert_eq!(cfg.embed.dimensions, GEMMA.dimensions);
    assert_eq!(cfg.hook.threshold, GEMMA.hook_threshold as f32);
    rhebok::contexts::embedding::local_model::files::verify_against(&models, &specs).unwrap();
    assert!(
        r.lines.iter().any(|l| l.starts_with("model:")),
        "{:?}",
        r.lines
    );
    assert!(
        r.lines
            .iter()
            .any(|l| l.starts_with("embed:") && l.contains("local")),
        "{:?}",
        r.lines
    );
    assert!(
        r.lines.iter().any(|l| l.starts_with("index:")),
        "{:?}",
        r.lines
    );

    let mut made: Vec<String> = walk(tmp.path());
    made.sort();
    assert_eq!(
        made,
        vec![
            "cfg/config.toml",
            "cfg/config.toml.bak",
            "data/models/embeddinggemma-2/model.onnx",
            "data/models/embeddinggemma-2/model.onnx_data",
            "data/models/embeddinggemma-2/tokenizer.json",
            "data/models/embeddinggemma-2/verified",
        ]
    );
}

#[cfg(feature = "local-embed")]
fn walk(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                found.push(path.strip_prefix(root).unwrap().display().to_string());
            }
        }
    }
    found
}

#[cfg(feature = "local-embed")]
#[test]
fn set_up_with_no_config_file_writes_a_gemma_starter_set_to_local() {
    if !cfg!(feature = "local-embed") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("cfg/config.toml");
    let models = tmp.path().join("models");
    let (base, specs) = tiny_model();
    local::set_up(
        &path,
        false,
        &short_socket(),
        || Ok(()),
        |out| local::fetch_model(&base, &models, &specs, out),
        &mut Vec::new(),
    )
    .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with(STARTER_CONFIG), "{text}");
    let cfg = Config::load_from(&path);
    assert_eq!(cfg.embed.backend, EmbedBackend::Local);
    assert_eq!(cfg.embed.model, GEMMA.model);
}

#[test]
fn set_up_refuses_before_fetching_and_never_writes_the_backend_when_a_step_fails() {
    if !cfg!(feature = "local-embed") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.toml");
    std::fs::write(&path, EXISTING_CONFIG).unwrap();
    let never = |_: &mut dyn Write| -> anyhow::Result<String> {
        panic!("nothing is fetched after a refusal")
    };

    let err = local::set_up(
        &path,
        false,
        &short_socket(),
        || anyhow::bail!("dlopen failed"),
        never,
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(err.to_string(), local::RUNTIME_NEEDED);
    let err = local::set_up(
        &path,
        true,
        &short_socket(),
        || Ok(()),
        never,
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        rhebok::contexts::embedding::LOCAL_REMOTE_CONFLICT
    );

    let err = local::set_up(
        &path,
        false,
        &long_socket(),
        || panic!("the runtime is not checked once the socket path is refused"),
        never,
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        rhebok::contexts::embedding::local_model::socket::SOCKET_PATH_TOO_LONG
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), EXISTING_CONFIG);

    let err = local::set_up(
        &path,
        false,
        &short_socket(),
        || Ok(()),
        |_| anyhow::bail!("download stalled"),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert!(format!("{err:#}").contains("download stalled"), "{err:#}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), EXISTING_CONFIG);

    let unacceptable = format!(
        "[embed]\nmodel = \"{}\"\nkeep_alive = \"-1\"\n",
        GEMMA.model
    );
    std::fs::write(&path, &unacceptable).unwrap();
    let models = tmp.path().join("models");
    let (base, specs) = tiny_model();
    let err = local::set_up(
        &path,
        false,
        &short_socket(),
        || Ok(()),
        |out| local::fetch_model(&base, &models, &specs, out),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert!(format!("{err:#}").contains("keep_alive"), "{err:#}");
    assert_eq!(Config::load_from(&path).embed.backend, EmbedBackend::Ollama);
}

const EG2_FILES: &str = "RHEBOK_EG2_FILES";

fn real_model_files() -> PathBuf {
    match std::env::var(EG2_FILES) {
        Ok(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => panic!(
            "set {EG2_FILES} to a folder holding the pinned EmbeddingGemma-2 ONNX files: \
             onnx/model.onnx, onnx/model.onnx_data and tokenizer.json"
        ),
    }
}

#[test]
#[ignore = "needs RHEBOK_EG2_FILES: a folder with the pinned EmbeddingGemma-2 ONNX files, outside the repo"]
fn the_pinned_files_download_verify_and_are_not_fetched_twice() {
    let source = real_model_files();
    let routes = rhebok::contexts::embedding::local_model::files::FILES
        .iter()
        .map(|f| route(f.remote, std::fs::read(source.join(f.remote)).unwrap()))
        .collect();
    let (base, hits) = serve_files(routes);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("models/embeddinggemma-2");

    let started = std::time::Instant::now();
    let mut out = Vec::new();
    let line = local::fetch_model(
        &base,
        &dir,
        &rhebok::contexts::embedding::local_model::files::FILES,
        &mut out,
    )
    .unwrap();
    eprint!("{}", String::from_utf8_lossy(&out));
    eprintln!("{line} ({:.1}s)", started.elapsed().as_secs_f64());
    assert_eq!(hits.load(Ordering::SeqCst), 3);
    assert_eq!(
        progress_lines(&out, "model.onnx_data").last().unwrap(),
        "model.onnx_data 1084 / 1084 MB"
    );
    assert_eq!(
        progress_lines(&out, "tokenizer.json").last().unwrap(),
        "tokenizer.json 32 / 32 MB"
    );
    assert_eq!(
        progress_lines(&out, "model.onnx").last().unwrap(),
        "model.onnx 421 / 421 KB"
    );
    rhebok::contexts::embedding::local_model::files::verify_hashing(&dir).unwrap();
    assert!(rhebok::contexts::embedding::local_model::files::first_problem_by_stat(&dir).is_none());

    let started = std::time::Instant::now();
    let mut again = Vec::new();
    let line = local::fetch_model(
        &base,
        &dir,
        &rhebok::contexts::embedding::local_model::files::FILES,
        &mut again,
    )
    .unwrap();
    eprintln!("{line} ({:.1}s)", started.elapsed().as_secs_f64());
    assert_eq!(hits.load(Ordering::SeqCst), 3);
    assert!(again.is_empty());
}

#[test]
fn set_up_refuses_a_saved_model_that_is_not_gemma_and_leaves_the_config_alone() {
    if !cfg!(feature = "local-embed") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.toml");
    let qwen = format!(
        "sources = []\n\n[embed]\nollama_url = \"{UNREACHABLE}\"\nmodel = \"{}\"\n",
        QWEN3.model
    );
    std::fs::write(&path, &qwen).unwrap();
    let err = local::set_up(
        &path,
        false,
        &short_socket(),
        || panic!("the runtime is not checked once the model is refused"),
        |_: &mut dyn Write| -> anyhow::Result<String> { panic!("nothing is fetched") },
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        rhebok::contexts::embedding::LOCAL_GEMMA_ONLY
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), qwen);
    assert!(!tmp.path().join("config.toml.bak").exists());
}

#[test]
fn set_up_refuses_a_config_that_runs_the_default_model_and_leaves_it_byte_identical() {
    if !cfg!(feature = "local-embed") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.toml");
    std::fs::write(&path, DEFAULT_MODEL_CONFIG).unwrap();
    assert_eq!(Config::load_from(&path).embed.model, QWEN3.model);
    let err = local::set_up(
        &path,
        false,
        &short_socket(),
        || panic!("the runtime is not checked once the model is refused"),
        |_: &mut dyn Write| -> anyhow::Result<String> { panic!("nothing is fetched") },
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        rhebok::contexts::embedding::LOCAL_GEMMA_ONLY
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        DEFAULT_MODEL_CONFIG
    );
    assert!(!tmp.path().join("config.toml.bak").exists());
}

#[test]
fn the_model_local_setup_checks_is_the_one_the_config_resolves_to() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.toml");
    assert_eq!(local::resolved_model(&path).unwrap(), None);
    local::refuse_another_model(&path).unwrap();
    std::fs::write(&path, DEFAULT_MODEL_CONFIG).unwrap();
    assert_eq!(
        local::resolved_model(&path).unwrap().as_deref(),
        Some(QWEN3.model)
    );
    std::fs::write(&path, EXISTING_CONFIG).unwrap();
    assert_eq!(
        local::resolved_model(&path).unwrap().as_deref(),
        Some(GEMMA.model)
    );
    local::refuse_another_model(&path).unwrap();
    std::fs::write(&path, "[embed\n").unwrap();
    let err = local::refuse_another_model(&path).unwrap_err();
    assert!(format!("{err:#}").contains("does not parse"), "{err:#}");
}

#[cfg(feature = "local-embed")]
#[test]
fn embed_setup_on_a_config_that_runs_the_default_model_refuses_and_changes_nothing() {
    let s = Scratch::new();
    std::fs::write(s.config(), DEFAULT_MODEL_CONFIG).unwrap();
    let out = s.embed_setup();
    assert!(!out.status.success(), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(
        err.contains(rhebok::contexts::embedding::LOCAL_GEMMA_ONLY),
        "{err}"
    );
    assert_eq!(
        std::fs::read_to_string(s.config()).unwrap(),
        DEFAULT_MODEL_CONFIG
    );
    assert!(!s.data().join("models").exists());
    assert!(!s.path().join("cfg/config.toml.bak").exists());
}

#[cfg(feature = "local-embed")]
#[test]
fn embed_setup_on_a_qwen_config_refuses_and_changes_nothing() {
    let s = Scratch::new();
    let qwen = format!(
        "sources = []\n\n[embed]\nollama_url = \"{UNREACHABLE}\"\nmodel = \"{}\"\n",
        QWEN3.model
    );
    std::fs::write(s.config(), &qwen).unwrap();
    let out = s.embed_setup();
    assert!(!out.status.success(), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(
        err.contains(rhebok::contexts::embedding::LOCAL_GEMMA_ONLY),
        "{err}"
    );
    assert_eq!(std::fs::read_to_string(s.config()).unwrap(), qwen);
    assert!(!s.data().join("models").exists());
    assert!(!s.path().join("cfg/config.toml.bak").exists());
}

#[cfg(feature = "local-embed")]
#[test]
fn embed_setup_records_its_final_error_for_the_dashboard() {
    let s = Scratch::new();
    let record_at = s.path().join("setup.outcome");
    let out = s.embed_setup_with(&["--outcome-file", record_at.to_str().unwrap()]);
    assert!(!out.status.success(), "{}", stderr(&out));
    s.assert_nothing_was_touched();
    let record = std::fs::read_to_string(&record_at).unwrap();
    let v: serde_json::Value = serde_json::from_str(&record).unwrap();
    assert_eq!(v["ok"], false, "{v}");
    let error = v["error"].as_str().unwrap();
    assert!(error.contains(local::RUNTIME_NEEDED), "{error}");
    assert!(!error.contains('\n'), "{error}");
    assert!(v["pid"].as_u64().unwrap() > 0, "{v}");
}

#[cfg(feature = "local-embed")]
#[test]
fn install_local_refuses_a_data_folder_too_deep_for_the_socket_before_downloading() {
    let s = Scratch::new();
    let deep = s
        .data()
        .join("d".repeat(rhebok::contexts::embedding::local_model::socket::MAX_SOCKET_PATH))
        .join("db");
    let out = s.install_with_env(
        &["--embed-backend", "local", "--yes"],
        &[("RHEBOK_DB", deep.to_str().unwrap())],
    );
    assert!(!out.status.success(), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(
        err.contains(rhebok::contexts::embedding::local_model::socket::SOCKET_PATH_TOO_LONG),
        "{err}"
    );
    s.assert_nothing_was_touched();
}
