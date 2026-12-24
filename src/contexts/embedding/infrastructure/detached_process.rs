use crate::shared::infrastructure::log_file::open_log_for_append;
use std::time::Duration;

pub fn spawn_detached(
    log: &std::path::Path,
    marker_ext: &str,
    args: &[&str],
    window: Duration,
) -> std::io::Result<Option<u32>> {
    let marker = log.with_extension(marker_ext);
    let in_flight = std::fs::metadata(&marker)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < window);
    if in_flight {
        return Ok(None);
    }
    std::fs::write(&marker, std::process::id().to_string())?;
    let sink = || {
        open_log_for_append(log)
            .map(std::process::Stdio::from)
            .unwrap_or_else(|_| std::process::Stdio::null())
    };
    let exe = std::env::current_exe()?;
    let mut command = std::process::Command::new(exe);
    command
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(sink())
        .stderr(sink());
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let child = command.spawn()?;
    Ok(Some(child.id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embed::local::spawn_embed_server;
    use crate::embed::local::EMBED_START_WINDOW;

    fn reap(pid: u32) {
        let mut status = 0;
        unsafe { libc::waitpid(pid as libc::pid_t, &mut status, 0) };
    }

    #[test]
    fn a_fresh_start_marker_suppresses_a_second_spawn() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("db.log");
        let first = spawn_detached(&log, "eload", &["--list"], EMBED_START_WINDOW).unwrap();
        let pid = first.expect("the first start spawns");
        reap(pid);
        assert!(dir.path().join("db.eload").exists());
        let second = spawn_detached(&log, "eload", &["--list"], EMBED_START_WINDOW).unwrap();
        assert_eq!(second, None);
    }

    #[test]
    #[ignore]
    fn a_child_that_holds_still_for_a_process_group_check() {
        std::thread::sleep(Duration::from_secs(30));
    }

    #[test]
    fn a_detached_child_runs_in_its_own_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("db.log");
        let args = [
            "--exact",
            "contexts::embedding::infrastructure::detached_process::tests::a_child_that_holds_still_for_a_process_group_check",
            "--ignored",
        ];
        let pid = spawn_detached(&log, "eload", &args, EMBED_START_WINDOW)
            .unwrap()
            .expect("the first start spawns");
        let group = unsafe { libc::getpgid(pid as libc::pid_t) };
        unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
        reap(pid);
        assert_eq!(group, pid as libc::pid_t);
    }

    #[test]
    fn the_embed_server_starts_behind_its_own_marker() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("db.log");
        let pid = spawn_embed_server(&log)
            .unwrap()
            .expect("the first start spawns");
        reap(pid);
        assert!(dir.path().join("db.eload").exists());
        assert_eq!(spawn_embed_server(&log).unwrap(), None);
    }

    #[test]
    fn a_stale_start_marker_allows_a_spawn() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("db.log");
        let marker = dir.path().join("db.eload");
        std::fs::write(&marker, "1").unwrap();
        let stale = std::time::SystemTime::now() - Duration::from_secs(31);
        std::fs::File::options()
            .write(true)
            .open(&marker)
            .unwrap()
            .set_modified(stale)
            .unwrap();
        let spawned = spawn_detached(&log, "eload", &["--list"], EMBED_START_WINDOW).unwrap();
        reap(spawned.expect("a stale marker does not block a start"));
    }
}
