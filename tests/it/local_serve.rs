use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Once;
use std::time::{Duration, Instant};

fn short_dir() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("r")
        .tempdir_in("/tmp")
        .unwrap()
}

fn pay_the_first_exec_cost_outside_the_deadline() {
    static WARM: Once = Once::new();
    WARM.call_once(|| {
        let _ = Command::new(env!("CARGO_BIN_EXE_rhebok"))
            .arg("--version")
            .stdout(Stdio::null())
            .status();
    });
}

fn embed_serve(dir: &Path) -> Child {
    pay_the_first_exec_cost_outside_the_deadline();
    let mut command = Command::new(env!("CARGO_BIN_EXE_rhebok"));
    command
        .arg("embed-serve")
        .env_clear()
        .env("RHEBOK_DB", dir.join("db"))
        .env("RHEBOK_CONFIG", dir.join("config.toml"))
        .env("HOME", dir)
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let runtime = Path::new("/opt/homebrew/lib/libonnxruntime.dylib");
    if runtime.exists() {
        command.env("ORT_DYLIB_PATH", runtime);
    }
    command.spawn().unwrap()
}

fn wait_within(child: &mut Child, limit: Duration) -> ExitStatus {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("embed-serve did not exit within {limit:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn stderr_of(child: Child) -> String {
    String::from_utf8_lossy(&child.wait_with_output().unwrap().stderr).into_owned()
}

#[cfg(feature = "local-embed")]
#[test]
fn embed_serve_without_model_files_exits_and_leaves_no_socket() {
    let dir = short_dir();
    let mut child = embed_serve(dir.path());
    let status = wait_within(&mut child, Duration::from_secs(5));
    let stderr = stderr_of(child);
    assert_eq!(status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("rhebok install --embed-backend local"),
        "{stderr}"
    );
    assert!(!dir.path().join("db.embed.sock").exists(), "{stderr}");
}

#[test]
fn a_second_embed_serve_exits_zero_while_one_is_live() {
    let dir = short_dir();
    let socket = dir.path().join("db.embed.sock");
    let bound = rhebok::contexts::embedding::local_model::socket::bind_single(&socket)
        .unwrap()
        .expect("the test's own server binds first");
    let mut child = embed_serve(dir.path());
    let status = wait_within(&mut child, Duration::from_secs(2));
    let stderr = stderr_of(child);
    assert_eq!(status.code(), Some(0), "{stderr}");
    assert!(stderr.contains("already running"), "{stderr}");
    let mut client = UnixStream::connect(&socket).expect("the live socket survives");
    client.write_all(b"x").unwrap();
    assert!(bound.listener.accept().is_ok());
}

#[test]
fn a_starter_that_finds_a_live_server_clears_the_start_marker() {
    let dir = short_dir();
    let socket = dir.path().join("db.embed.sock");
    let _bound = rhebok::contexts::embedding::local_model::socket::bind_single(&socket)
        .unwrap()
        .expect("the test's own server binds first");
    let marker = dir.path().join("db.eload");
    std::fs::write(&marker, "1").unwrap();
    let mut child = embed_serve(dir.path());
    let status = wait_within(&mut child, Duration::from_secs(2));
    let stderr = stderr_of(child);
    assert_eq!(status.code(), Some(0), "{stderr}");
    assert!(stderr.contains("already running"), "{stderr}");
    assert!(!marker.exists(), "{stderr}");
}

#[test]
#[ignore = "needs ONNX Runtime and the 1 GB model; RHEBOK_LOCAL_MODEL_DIR"]
fn a_server_that_loads_and_exits_when_asked_clears_its_start_and_failure_markers() {
    let source = std::path::PathBuf::from(
        std::env::var_os("RHEBOK_LOCAL_MODEL_DIR").expect("set RHEBOK_LOCAL_MODEL_DIR"),
    );
    let dir = short_dir();
    let models = dir.path().join("models").join("embeddinggemma-2");
    std::fs::create_dir_all(&models).unwrap();
    for file in rhebok::contexts::embedding::local_model::files::FILES {
        std::os::unix::fs::symlink(source.join(file.remote), models.join(file.local)).unwrap();
    }
    let marker = dir.path().join("db.eload");
    std::fs::write(&marker, "1").unwrap();
    let failure = dir.path().join("db.efail");
    std::fs::write(&failure, "an earlier server could not load").unwrap();
    let socket = dir.path().join("db.embed.sock");
    let mut child = embed_serve(dir.path());
    let deadline = Instant::now() + Duration::from_secs(120);
    let reply = loop {
        assert!(Instant::now() < deadline, "the server never answered");
        if let Ok(mut stream) = UnixStream::connect(&socket) {
            stream.write_all(b"{\"v\":1,\"kind\":\"exit\"}\n").unwrap();
            let mut reply = String::new();
            std::io::BufRead::read_line(&mut std::io::BufReader::new(stream), &mut reply).unwrap();
            break reply;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let status = wait_within(&mut child, Duration::from_secs(30));
    let stderr = stderr_of(child);
    assert_eq!(status.code(), Some(0), "{reply}{stderr}");
    assert!(stderr.contains("asked to exit"), "{stderr}");
    assert!(!marker.exists(), "{stderr}");
    assert!(!failure.exists(), "{stderr}");
}

#[test]
fn a_bind_failure_is_recorded_for_status_and_the_next_prompt() {
    let dir = short_dir();
    std::fs::create_dir(dir.path().join("db.embed.sock")).unwrap();
    std::fs::write(dir.path().join("db.embed.sock").join("x"), "").unwrap();
    let mut child = embed_serve(dir.path());
    let status = wait_within(&mut child, Duration::from_secs(5));
    let stderr = stderr_of(child);
    assert_eq!(status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("could not bind its socket"), "{stderr}");
    let recorded = std::fs::read_to_string(dir.path().join("db.efail")).unwrap_or_default();
    assert!(
        recorded.starts_with("could not bind its socket: "),
        "{recorded:?} {stderr}"
    );
    assert!(recorded.contains("db.embed.sock"), "{recorded}");
    assert!(!recorded.contains('\n'), "{recorded}");
}

#[test]
fn a_data_folder_too_deep_for_the_socket_is_not_recorded_as_a_load_failure() {
    let dir = short_dir();
    let deep = dir
        .path()
        .join("d".repeat(rhebok::contexts::embedding::local_model::socket::MAX_SOCKET_PATH));
    std::fs::create_dir_all(&deep).unwrap();
    let mut child = embed_serve(&deep);
    let status = wait_within(&mut child, Duration::from_secs(5));
    let stderr = stderr_of(child);
    assert_eq!(status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("RHEBOK_DB"), "{stderr}");
    assert!(!deep.join("db.efail").exists(), "{stderr}");
}
