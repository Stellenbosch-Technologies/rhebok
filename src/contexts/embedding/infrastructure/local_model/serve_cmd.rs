use crate::contexts::embedding::choice::GEMMA;
use crate::contexts::embedding::local_model::model::LocalModel;
use crate::contexts::embedding::local_model::server::{rss_bytes, serve, ExitReason, ServeOptions};
use crate::contexts::embedding::local_model::socket::{bind_single, socket_path};
use crate::shared::domain::config::Config;
use crate::shared::infrastructure::index_paths::IndexPaths;
use anyhow::Result;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::time::{Duration, Instant};

const FALLBACK_IDLE: Duration = Duration::from_secs(30 * 60);
pub const SHORTEST_IDLE: Duration = Duration::from_secs(60);
const MIB: u64 = 1024 * 1024;

static SOCKET_TO_REMOVE: AtomicPtr<libc::c_char> = AtomicPtr::new(std::ptr::null_mut());

pub fn run(cfg: &Config) -> i32 {
    let path = socket_path();
    eprintln!(
        "rhebok: embed server starting \u{2014} pid {}, socket {}",
        std::process::id(),
        path.display()
    );
    let bound = match bind_single(&path) {
        Ok(Some(bound)) => bound,
        Ok(None) => {
            eprintln!("rhebok: embed server already running at {}", path.display());
            clear_start_marker();
            return 0;
        }
        Err(e) => {
            eprintln!("rhebok: embed server could not bind its socket \u{2014} {e:#}");
            if crate::contexts::embedding::local_model::socket::fits(&path) {
                record_load_failure(&format!("could not bind its socket: {e:#}"));
            }
            return 1;
        }
    };
    let (listener, live) = bound.split();
    remove_socket_on_termination(&path);
    let code = load_and_serve(cfg, listener);
    remove_socket(&path);
    SOCKET_TO_REMOVE.store(std::ptr::null_mut(), Ordering::SeqCst);
    if code == 0 {
        clear_start_marker();
    }
    drop(live);
    code
}

fn record_load_failure(reason: &str) {
    let line = reason.replace(['\n', '\r'], " ");
    if let Err(e) = std::fs::write(
        crate::contexts::embedding::local_model::socket::load_failure_path(),
        line,
    ) {
        eprintln!("rhebok: embed server could not record why it failed \u{2014} {e}");
    }
}

fn clear_start_marker() {
    let _ = std::fs::remove_file(IndexPaths::of(Config::db_path()).embed_load_marker());
}

fn load_and_serve(cfg: &Config, listener: UnixListener) -> i32 {
    let idle = idle_limit(cfg);
    let started = Instant::now();
    let model = match open_model() {
        Ok(model) => model,
        Err(e) => {
            eprintln!("rhebok: embed server could not load the model \u{2014} {e:#}");
            record_load_failure(&format!("{e:#}"));
            return 1;
        }
    };
    let _ =
        std::fs::remove_file(crate::contexts::embedding::local_model::socket::load_failure_path());
    eprintln!(
        "rhebok: embed server loaded {} in {} ms, rss {} MB, exits after {}s idle",
        GEMMA.model,
        started.elapsed().as_millis(),
        rss_bytes() / MIB,
        idle.as_secs()
    );
    let opts = ServeOptions {
        model_id: GEMMA.model.to_string(),
        idle,
    };
    match serve(listener, model, opts) {
        Ok(ExitReason::Idle) => {
            eprintln!(
                "rhebok: embed server exiting \u{2014} idle for {}s",
                idle.as_secs()
            );
            0
        }
        Ok(ExitReason::Asked) => {
            eprintln!("rhebok: embed server exiting \u{2014} asked to exit");
            0
        }
        Err(e) => {
            eprintln!("rhebok: embed server stopped \u{2014} {e:#}");
            1
        }
    }
}

fn idle_limit(cfg: &Config) -> Duration {
    match cfg.embed.keep_alive.as_duration() {
        Ok(Some(limit)) if limit >= SHORTEST_IDLE => limit,
        _ => {
            eprintln!(
                "rhebok: embed server cannot use keep_alive {} (forever, unparseable or under {}s); exiting after {}s idle instead",
                cfg.embed.keep_alive,
                SHORTEST_IDLE.as_secs(),
                FALLBACK_IDLE.as_secs()
            );
            FALLBACK_IDLE
        }
    }
}

#[cfg(feature = "local-embed")]
fn open_model() -> Result<Box<dyn LocalModel>> {
    let model = crate::contexts::embedding::local_model::model::OrtGemma::open(
        &crate::contexts::embedding::local_model::files::model_dir(),
        None,
    )?;
    Ok(Box::new(model))
}

#[cfg(not(feature = "local-embed"))]
fn open_model() -> Result<Box<dyn LocalModel>> {
    anyhow::bail!(
        "this build of rhebok has no local embedding backend \u{2014} install a release build, or set [embed] backend = \"ollama\""
    )
}

fn remove_socket(path: &Path) {
    if let Err(e) = std::fs::remove_file(path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            eprintln!(
                "rhebok: embed server could not remove {} \u{2014} {e}",
                path.display()
            );
        }
    }
}

extern "C" fn remove_socket_and_die(signal: libc::c_int) {
    let path = SOCKET_TO_REMOVE.load(Ordering::SeqCst);
    unsafe {
        if !path.is_null() {
            libc::unlink(path);
        }
        libc::signal(signal, libc::SIG_DFL);
        libc::raise(signal);
    }
}

fn remove_socket_on_termination(path: &Path) {
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return;
    };
    SOCKET_TO_REMOVE.store(path.into_raw(), Ordering::SeqCst);
    let handler = remove_socket_and_die as extern "C" fn(libc::c_int) as libc::sighandler_t;
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        unsafe { libc::signal(signal, handler) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::domain::config::KeepAlive;

    fn limit_for(keep_alive: KeepAlive) -> Duration {
        let mut cfg = Config::default();
        cfg.embed.keep_alive = keep_alive;
        idle_limit(&cfg)
    }

    #[test]
    fn a_keep_alive_of_zero_falls_back_to_the_default_idle_limit() {
        assert_eq!(limit_for(KeepAlive::from("0")), FALLBACK_IDLE);
        assert_eq!(limit_for(KeepAlive::Seconds(0)), FALLBACK_IDLE);
    }

    #[test]
    fn a_keep_alive_under_a_minute_falls_back_to_the_default_idle_limit() {
        assert_eq!(limit_for(KeepAlive::from("59s")), FALLBACK_IDLE);
    }

    #[test]
    fn a_usable_keep_alive_is_the_idle_limit() {
        assert_eq!(limit_for(KeepAlive::from("1m")), Duration::from_secs(60));
        assert_eq!(
            limit_for(KeepAlive::from("45m")),
            Duration::from_secs(45 * 60)
        );
    }

    #[test]
    fn forever_and_unparseable_fall_back_to_the_default_idle_limit() {
        assert_eq!(limit_for(KeepAlive::Seconds(-1)), FALLBACK_IDLE);
        assert_eq!(limit_for(KeepAlive::from("soon")), FALLBACK_IDLE);
    }
}
