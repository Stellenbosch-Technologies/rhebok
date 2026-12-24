use crate::shared::domain::config::{Config, EmbedBackend};
use crate::shared::domain::ocr_engine::EngineKind;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
macro_rules! runtime_install {
    () => {
        "brew install onnxruntime"
    };
}

#[cfg(not(target_os = "macos"))]
macro_rules! runtime_install {
    () => {
        "download onnxruntime-linux from github.com/microsoft/onnxruntime/releases and copy its lib/libonnxruntime.so* into /usr/local/lib"
    };
}

pub const RUNTIME_INSTALL: &str = runtime_install!();
pub const RUNTIME_FIX: &str = concat!(runtime_install!(), " (or set ort_dylib_path under [pdf])");
pub const RUNTIME_NEEDED: &str = concat!(
    "ONNX Runtime is needed for local embedding: ",
    runtime_install!(),
    ", then run this again"
);
pub const PROCESS_NEEDS_RUNTIME: &str = concat!(
    "process cannot start \u{2014} ONNX Runtime is not installed: ",
    runtime_install!()
);

const RUNTIME_VAR: &str = "ORT_DYLIB_PATH";
const RUNTIME_STEM: &str = "onnxruntime";

#[derive(Debug, Clone, thiserror::Error)]
#[error("ONNX Runtime could not be loaded: {0}")]
pub struct RuntimeUnavailable(pub String);

pub fn library_dirs(os: &str) -> Vec<PathBuf> {
    let dirs: &[&str] = match os {
        "macos" => &["/opt/homebrew/lib", "/usr/local/lib", "/usr/lib"],
        _ => &[
            "/usr/local/lib",
            "/usr/lib",
            "/usr/lib/x86_64-linux-gnu",
            "/usr/lib/aarch64-linux-gnu",
            "/usr/lib64",
        ],
    };
    dirs.iter().map(PathBuf::from).collect()
}

fn shared_library_suffix(os: &str) -> &'static str {
    match os {
        "macos" => "dylib",
        _ => "so",
    }
}

pub(crate) fn find_library(os: &str, dirs: &[PathBuf], stem: &str) -> Option<PathBuf> {
    let unversioned = format!("lib{stem}.{}", shared_library_suffix(os));
    dirs.iter().find_map(|dir| {
        let plain = dir.join(&unversioned);
        if plain.exists() {
            return Some(plain);
        }
        if os == "macos" {
            return None;
        }
        highest_versioned_soname(dir, &unversioned)
    })
}

fn highest_versioned_soname(dir: &Path, unversioned: &str) -> Option<PathBuf> {
    let prefix = format!("{unversioned}.");
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let version: Vec<u64> = name
                .strip_prefix(&prefix)?
                .split('.')
                .map(|part| part.parse().ok())
                .collect::<Option<_>>()?;
            Some((version, entry.path()))
        })
        .filter(|(_, path)| path.exists())
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, path)| path)
}

/// Where a native library usually lives when a package manager put it there.
///
/// Probing is the NORMAL path on macOS, not a fallback: `ort` loads ONNX
/// Runtime with a bare `dlopen`, and `/opt/homebrew/lib` is not on its search
/// path. Without this, OCR would look enabled
/// and never once run.
fn probe_runtime(explicit: Option<&Path>, os: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    match explicit {
        Some(p) if p.exists() => Some(p.to_path_buf()),
        _ => find_library(os, dirs, RUNTIME_STEM),
    }
}

/// Where a library will be loaded from, if anywhere. An environment variable
/// always wins, exactly as `resolve_runtime_path` honours it.
fn locate_runtime_from(
    env: Option<&OsStr>,
    explicit: Option<&Path>,
    os: &str,
    dirs: &[PathBuf],
) -> Option<PathBuf> {
    if let Some(set) = env.filter(|set| !set.is_empty()) {
        // Existence is checked even here. Reporting a variable's value back as
        // "found" would turn a typo'd path into a confident lie, which is the
        // failure this whole line of output exists to prevent.
        let set = PathBuf::from(set);
        return set.exists().then_some(set);
    }
    probe_runtime(explicit, os, dirs)
}

pub fn locate_runtime(explicit: Option<&Path>) -> Option<PathBuf> {
    let os = std::env::consts::OS;
    locate_runtime_from(
        std::env::var_os(RUNTIME_VAR).as_deref(),
        explicit,
        os,
        &library_dirs(os),
    )
}

pub fn runtime_wanted(cfg: &Config) -> bool {
    EngineKind::for_choice(cfg.pdf.ocr_engine).needs_onnx_runtime()
        || cfg.embed.backend == EmbedBackend::Local
}

fn runtime_path_to_set(
    cfg: &Config,
    env: Option<&OsStr>,
    os: &str,
    dirs: &[PathBuf],
) -> Option<PathBuf> {
    if !runtime_wanted(cfg) || env.is_some_and(|set| !set.is_empty()) {
        return None;
    }
    probe_runtime(cfg.pdf.ort_dylib_path.as_deref(), os, dirs)
}

pub fn resolve_runtime_path(cfg: &Config) {
    let os = std::env::consts::OS;
    if let Some(found) = runtime_path_to_set(
        cfg,
        std::env::var_os(RUNTIME_VAR).as_deref(),
        os,
        &library_dirs(os),
    ) {
        std::env::set_var(RUNTIME_VAR, found);
    }
}

#[cfg(feature = "onnx")]
pub struct Latch(std::sync::Mutex<Option<Result<(), RuntimeUnavailable>>>);

#[cfg(feature = "onnx")]
impl Latch {
    pub const fn new() -> Latch {
        Latch(std::sync::Mutex::new(None))
    }

    pub fn once(
        &self,
        load: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), RuntimeUnavailable> {
        let mut outcome = self.0.lock().unwrap_or_else(|e| e.into_inner());
        outcome
            .get_or_insert_with(|| contained(load).map_err(RuntimeUnavailable))
            .clone()
    }
}

#[cfg(feature = "onnx")]
impl Default for Latch {
    fn default() -> Latch {
        Latch::new()
    }
}

#[cfg(feature = "onnx")]
fn contained(load: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(load)).unwrap_or_else(|panic| {
        let reason = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or("no message");
        Err(format!("the loader panicked: {reason}"))
    })
}

#[cfg(feature = "onnx")]
pub fn ensure_loaded() -> Result<(), RuntimeUnavailable> {
    static RUNTIME: Latch = Latch::new();
    RUNTIME.once(|| {
        ort::init_from(runtime_load_path()).map_err(|e| e.to_string())?;
        ort::api();
        Ok(())
    })
}

#[cfg(feature = "onnx")]
pub fn environment() -> Result<ort::environment::Environment, RuntimeUnavailable> {
    static ENVIRONMENT: std::sync::OnceLock<
        Result<ort::environment::Environment, RuntimeUnavailable>,
    > = std::sync::OnceLock::new();
    ensure_loaded()?;
    ENVIRONMENT
        .get_or_init(|| build_environment().map_err(RuntimeUnavailable))
        .clone()
}

#[cfg(feature = "onnx")]
fn build_environment() -> Result<ort::environment::Environment, String> {
    let environment = match ort::init().with_name("rhebok").build() {
        Ok(environment) => quiet(environment),
        #[cfg(feature = "ocr")]
        Err(_) => {
            return oar_ocr::core::inference::initialize_ort_environment()
                .map(quiet)
                .map_err(|e| e.to_string())
        }
        #[cfg(not(feature = "ocr"))]
        Err(e) => return Err(e.to_string()),
    };
    #[cfg(feature = "ocr")]
    oar_ocr::core::inference::set_ort_environment(environment.clone())
        .map_err(|e| e.to_string())?;
    Ok(environment)
}

#[cfg(feature = "onnx")]
fn quiet(environment: ort::environment::Environment) -> ort::environment::Environment {
    environment.set_log_level(ort::logging::LogLevel::Error);
    environment
}

#[cfg(feature = "onnx")]
fn runtime_load_path() -> PathBuf {
    match std::env::var_os(RUNTIME_VAR) {
        Some(set) if !set.is_empty() => PathBuf::from(set),
        _ => PathBuf::from(format!(
            "{}{RUNTIME_STEM}{}",
            std::env::consts::DLL_PREFIX,
            std::env::consts::DLL_SUFFIX
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(feature = "onnx")]
    fn a_failed_load_is_never_attempted_again() {
        use std::sync::atomic::Ordering::SeqCst;
        let latch = Latch::new();
        let calls = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    let r = latch.once(|| {
                        calls.fetch_add(1, SeqCst);
                        Err("no dylib".into())
                    });
                    assert_eq!(r.unwrap_err().0, "no dylib");
                });
            }
        });
        assert_eq!(calls.load(SeqCst), 1);
    }

    #[test]
    #[cfg(feature = "onnx")]
    fn a_successful_load_is_cached() {
        let latch = Latch::new();
        assert!(latch.once(|| Ok(())).is_ok());
        assert!(latch.once(|| panic!("loaded twice")).is_ok());
    }

    #[test]
    #[cfg(feature = "onnx")]
    fn a_load_that_panics_is_never_attempted_again() {
        let latch = Latch::new();
        let first = latch.once(|| panic!("no OrtGetApiBase"));
        assert!(first.unwrap_err().0.contains("no OrtGetApiBase"));
        assert!(latch.once(|| Ok(())).is_err());
    }

    #[test]
    fn an_empty_environment_variable_is_treated_as_unset() {
        let dir = tempfile::tempdir().unwrap();
        let explicit = dir.path().join("libonnxruntime.dylib");
        std::fs::write(&explicit, b"x").unwrap();
        assert_eq!(
            locate_runtime_from(Some(OsStr::new("")), Some(&explicit), "macos", &[]),
            Some(explicit)
        );
    }

    #[cfg(feature = "ocr")]
    const ORDER_VAR: &str = "RHEBOK_ONNX_ENVIRONMENT_ORDER";

    #[test]
    #[cfg(feature = "ocr")]
    fn ocr_and_the_embedder_share_one_environment_in_either_order() {
        let Some(runtime) = locate_runtime(None) else {
            eprintln!("skipped: ONNX Runtime is not installed on this machine");
            return;
        };
        for order in ["ocr-first", "embedder-first"] {
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "contexts::embedding::infrastructure::onnx::tests::one_environment_in_a_fresh_process",
                    "--ignored",
                    "--nocapture",
                ])
                .env(ORDER_VAR, order)
                .env(RUNTIME_VAR, &runtime)
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&child.stdout);
            assert!(
                child.status.success() && stdout.contains("1 passed"),
                "{order}: {stdout}\n{}",
                String::from_utf8_lossy(&child.stderr)
            );
        }
    }

    #[cfg(feature = "ocr")]
    struct ChattyRuntimeEvents(std::sync::Arc<std::sync::atomic::AtomicUsize>);

    #[cfg(feature = "ocr")]
    impl tracing::Subscriber for ChattyRuntimeEvents {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            let meta = event.metadata();
            if meta.target() == "ort::logging" && *meta.level() > tracing::Level::WARN {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    #[cfg(feature = "ocr")]
    fn length_delimited(field: u8, body: &[u8]) -> Vec<u8> {
        [vec![field << 3 | 2, body.len() as u8], body.to_vec()].concat()
    }

    #[cfg(feature = "ocr")]
    fn float_scalar_value(name: &str) -> Vec<u8> {
        let dimension = length_delimited(1, &[0x08, 0x01]);
        let shape = length_delimited(2, &dimension);
        let tensor = length_delimited(1, &[vec![0x08, 0x01], shape].concat());
        let value_type = length_delimited(2, &tensor);
        [length_delimited(1, name.as_bytes()), value_type].concat()
    }

    #[cfg(feature = "ocr")]
    fn identity_model() -> Vec<u8> {
        let node = [
            length_delimited(1, b"x"),
            length_delimited(2, b"y"),
            length_delimited(4, b"Identity"),
        ]
        .concat();
        let graph = [
            length_delimited(1, &node),
            length_delimited(2, b"g"),
            length_delimited(11, &float_scalar_value("x")),
            length_delimited(12, &float_scalar_value("y")),
        ]
        .concat();
        [
            vec![0x08, 0x08],
            length_delimited(7, &graph),
            length_delimited(8, &[0x10, 0x0d]),
        ]
        .concat()
    }

    #[test]
    #[cfg(feature = "ocr")]
    #[ignore = "run in a fresh process by ocr_and_the_embedder_share_one_environment_in_either_order"]
    fn one_environment_in_a_fresh_process() {
        use oar_ocr::core::inference::initialize_ort_environment;
        use ort::AsPointer;
        let Some(order) = std::env::var_os(ORDER_VAR) else {
            return;
        };
        let chatty = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        tracing::subscriber::set_global_default(ChattyRuntimeEvents(chatty.clone())).unwrap();
        let (first, second) = if order == "ocr-first" {
            ensure_loaded().unwrap();
            let ocr = initialize_ort_environment().unwrap();
            (ocr, environment().unwrap())
        } else {
            let embedder = environment().unwrap();
            (embedder, initialize_ort_environment().unwrap())
        };
        assert_eq!(first.ptr(), second.ptr());
        assert_eq!(environment().unwrap().ptr(), first.ptr());
        chatty.store(0, std::sync::atomic::Ordering::SeqCst);
        let mut session = ort::session::Session::builder(&second)
            .unwrap()
            .commit_from_memory(&identity_model())
            .unwrap();
        let input = ort::value::Tensor::from_array(([1usize], vec![1.5f32])).unwrap();
        let outputs = session.run(ort::inputs!["x" => input]).unwrap();
        let (_, y) = outputs["y"].try_extract_tensor::<f32>().unwrap();
        assert_eq!(y, &[1.5]);
        assert_eq!(
            chatty.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "ONNX Runtime logged below Warning while loading and running a model"
        );
    }

    #[test]
    fn an_empty_environment_variable_does_not_stop_resolution() {
        let dir = tempfile::tempdir().unwrap();
        let explicit = dir.path().join("libonnxruntime.dylib");
        std::fs::write(&explicit, b"x").unwrap();
        let mut cfg = Config::default();
        cfg.embed.backend = EmbedBackend::Local;
        cfg.pdf.ort_dylib_path = Some(explicit.clone());

        assert_eq!(
            runtime_path_to_set(&cfg, Some(OsStr::new("")), "macos", &[]),
            Some(explicit.clone())
        );
        assert_eq!(
            runtime_path_to_set(&cfg, None, "macos", &[]),
            Some(explicit)
        );
        assert_eq!(
            runtime_path_to_set(
                &cfg,
                Some(OsStr::new("/set/by/the/user.dylib")),
                "macos",
                &[]
            ),
            None
        );
    }

    #[test]
    fn runtime_is_wanted_for_the_local_backend() {
        use crate::shared::domain::config::OcrEngineChoice;
        let mut cfg = Config::default();
        cfg.pdf.ocr_engine = OcrEngineChoice::Vision;
        cfg.embed.backend = EmbedBackend::Ollama;
        assert!(!runtime_wanted(&cfg));
        cfg.embed.backend = EmbedBackend::Local;
        assert!(runtime_wanted(&cfg));
    }

    #[test]
    fn an_explicit_runtime_path_that_does_not_exist_is_not_found() {
        assert_eq!(
            locate_runtime_from(
                None,
                Some(Path::new("/nope/libonnxruntime.dylib")),
                "macos",
                &[]
            ),
            None
        );
    }

    #[test]
    fn an_explicit_runtime_path_wins_over_the_usual_prefixes() {
        let dir = tempfile::tempdir().unwrap();
        let explicit = dir.path().join("libonnxruntime.dylib");
        std::fs::write(&explicit, b"x").unwrap();
        let os = std::env::consts::OS;

        assert_eq!(
            locate_runtime_from(None, Some(&explicit), os, &library_dirs(os)),
            Some(explicit.clone())
        );
        assert_eq!(
            find_library(os, &library_dirs(os), "not-a-real-library"),
            None
        );
    }

    #[test]
    fn the_environment_variable_wins_and_must_exist() {
        let dir = tempfile::tempdir().unwrap();
        let set = dir.path().join("libonnxruntime.dylib");
        let explicit = dir.path().join("explicit.dylib");
        std::fs::write(&explicit, b"x").unwrap();

        assert_eq!(
            locate_runtime_from(Some(set.as_os_str()), Some(&explicit), "macos", &[]),
            None
        );
        std::fs::write(&set, b"x").unwrap();
        assert_eq!(
            locate_runtime_from(Some(set.as_os_str()), Some(&explicit), "macos", &[]),
            Some(set)
        );
    }

    #[test]
    fn linux_probes_the_multiarch_dirs_and_macos_probes_homebrew() {
        let linux = library_dirs("linux");
        for dir in [
            "/usr/lib/x86_64-linux-gnu",
            "/usr/lib/aarch64-linux-gnu",
            "/usr/local/lib",
            "/usr/lib64",
        ] {
            assert!(linux.contains(&PathBuf::from(dir)), "{dir}: {linux:?}");
        }
        let mac = library_dirs("macos");
        assert!(mac.contains(&PathBuf::from("/opt/homebrew/lib")), "{mac:?}");
    }

    #[test]
    fn a_linux_dir_holding_only_versioned_sonames_yields_the_highest_version() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "libonnxruntime.so.1.9.0",
            "libonnxruntime.so.1.16.3",
            "libonnxruntime.so.1.16.3.bak",
            "libonnxruntime_providers_shared.so",
        ] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        let dirs = vec![dir.path().to_path_buf()];
        assert_eq!(
            find_library("linux", &dirs, "onnxruntime"),
            Some(dir.path().join("libonnxruntime.so.1.16.3"))
        );
        assert_eq!(find_library("macos", &dirs, "onnxruntime"), None);
    }

    #[test]
    fn an_unversioned_library_wins_over_its_versioned_sonames() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["libonnxruntime.so", "libonnxruntime.so.7"] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        let dirs = vec![dir.path().to_path_buf()];
        assert_eq!(
            find_library("linux", &dirs, "onnxruntime"),
            Some(dir.path().join("libonnxruntime.so"))
        );
        std::fs::write(dir.path().join("libonnxruntime.dylib"), b"x").unwrap();
        assert_eq!(
            find_library("macos", &dirs, "onnxruntime"),
            Some(dir.path().join("libonnxruntime.dylib"))
        );
    }
}
