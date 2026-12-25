use crate::shared::domain::config::Config;
use crate::shared::infrastructure::index_paths::IndexPaths;
use anyhow::{bail, Context, Result};
use std::ffi::OsString;
use std::fs::{File, OpenOptions, Permissions};
use std::io::ErrorKind;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};

pub const MAX_SOCKET_PATH: usize = 103;

pub const SOCKET_PATH_TOO_LONG: &str = "the data folder's path is too long for the embed process's socket; point RHEBOK_DB at a shorter path";

pub fn fits(path: &Path) -> bool {
    path.as_os_str().len() <= MAX_SOCKET_PATH
}

pub fn socket_path() -> PathBuf {
    IndexPaths::of(Config::db_path()).embed_socket()
}

pub fn load_failure_path() -> PathBuf {
    IndexPaths::of(Config::db_path()).embed_load_failure()
}

fn sibling(path: &Path, suffix: &str) -> OsString {
    let mut name: OsString = path.as_os_str().to_owned();
    name.push(suffix);
    name
}

fn open_lock_file(name: &OsString) -> Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(name)
        .with_context(|| format!("could not open {}", Path::new(name).display()))
}

struct FlockGuard(File);

impl FlockGuard {
    fn take(path: &Path) -> Result<Self> {
        let file = open_lock_file(&sibling(path, ".lock"))?;
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return Err(std::io::Error::last_os_error()).context("could not lock the embed socket");
        }
        Ok(Self(file))
    }
}

impl Drop for FlockGuard {
    fn drop(&mut self) {
        unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) };
    }
}

#[derive(Debug)]
pub struct LiveGuard(#[allow(dead_code)] File);

#[derive(Debug)]
pub struct Bound {
    pub listener: UnixListener,
    live: LiveGuard,
}

impl Bound {
    pub fn split(self) -> (UnixListener, LiveGuard) {
        (self.listener, self.live)
    }
}

fn take_live(path: &Path) -> Result<Option<LiveGuard>> {
    let file = open_lock_file(&sibling(path, ".live"))?;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(Some(LiveGuard(file)));
    }
    let error = std::io::Error::last_os_error();
    if error.kind() == ErrorKind::WouldBlock {
        return Ok(None);
    }
    Err(error).context("could not check whether an embed server is alive")
}

pub fn bind_single(path: &Path) -> Result<Option<Bound>> {
    let length = path.as_os_str().len();
    if length > MAX_SOCKET_PATH {
        bail!(
            "the embed socket path {} is {length} bytes, over the {MAX_SOCKET_PATH} a socket allows; point RHEBOK_DB at a shorter path",
            path.display()
        );
    }
    let _guard = FlockGuard::take(path)?;
    let Some(live) = take_live(path)? else {
        return Ok(None);
    };
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => {
            return Err(e).with_context(|| format!("could not remove stale {}", path.display()));
        }
    }
    let listener =
        UnixListener::bind(path).with_context(|| format!("could not bind {}", path.display()))?;
    std::fs::set_permissions(path, Permissions::from_mode(0o600))
        .with_context(|| format!("could not restrict {}", path.display()))?;
    Ok(Some(Bound { listener, live }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::{Arc, Barrier};

    fn short_dir() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("r")
            .tempdir_in("/tmp")
            .unwrap()
    }

    #[test]
    fn a_fresh_path_binds_with_mode_0600() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let listener = bind_single(&path).unwrap();
        assert!(listener.is_some());
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_live_listener_means_none() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let first = bind_single(&path).unwrap();
        assert!(first.is_some());
        assert!(bind_single(&path).unwrap().is_none());
    }

    #[test]
    fn a_stale_socket_file_is_removed_and_rebound() {
        let dir = short_dir();
        let path = dir.path().join("s");
        drop(UnixListener::bind(&path).unwrap());
        assert!(path.exists());
        let listener = bind_single(&path)
            .unwrap()
            .expect("stale file reclaimed")
            .listener;
        let mut client = UnixStream::connect(&path).unwrap();
        client.write_all(b"x").unwrap();
        let (mut server_side, _) = listener.accept().unwrap();
        let mut byte = [0u8; 1];
        server_side.read_exact(&mut byte).unwrap();
        assert_eq!(&byte, b"x");
    }

    #[test]
    fn racing_binders_yield_exactly_one_listener() {
        let dir = short_dir();
        let path = Arc::new(dir.path().join("s"));
        let barrier = Arc::new(Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let path = Arc::clone(&path);
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    let bound = bind_single(&path).unwrap();
                    if bound.is_none() {
                        assert!(UnixStream::connect(&*path).is_ok());
                    }
                    bound
                })
            })
            .collect();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let winners: Vec<_> = results.iter().flatten().collect();
        assert_eq!(winners.len(), 1);
        assert!(UnixStream::connect(&*path).is_ok());
        winners[0].listener.set_nonblocking(true).unwrap();
        let mut probe = UnixStream::connect(&*path).unwrap();
        probe.write_all(b"x").unwrap();
        assert!(winners[0].listener.accept().is_ok());
    }

    #[test]
    fn a_path_too_long_for_a_socket_is_refused_by_name() {
        let dir = short_dir();
        let path = dir.path().join("x".repeat(MAX_SOCKET_PATH));
        let message = format!("{:#}", bind_single(&path).unwrap_err());
        assert!(message.contains(path.to_str().unwrap()));
        assert!(message.contains("RHEBOK_DB"));
    }

    #[test]
    fn a_server_that_lost_its_socket_file_is_still_alive() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let held = bind_single(&path).unwrap().unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(bind_single(&path).unwrap().is_none());
        drop(held);
    }

    #[test]
    fn dropping_the_bound_server_lets_the_next_one_bind() {
        let dir = short_dir();
        let path = dir.path().join("s");
        let held = bind_single(&path).unwrap().unwrap();
        assert!(bind_single(&path).unwrap().is_none());
        drop(held);
        assert!(bind_single(&path).unwrap().is_some());
    }

    #[test]
    fn the_socket_lives_beside_the_database() {
        let database = Config::db_path();
        let socket = socket_path();
        let stem = database.file_stem().unwrap().to_str().unwrap();
        assert_eq!(
            socket.file_name().unwrap().to_str().unwrap(),
            format!("{stem}.embed.sock")
        );
        assert_eq!(socket.parent(), database.parent());
    }
}
