/// Is a process with this pid running?
///
/// Errs toward "alive": a false negative steals the lock from a running
/// indexer, which is the failure this whole mechanism exists to prevent, while
/// a false positive only makes the next run skip.
#[cfg(unix)]
pub fn pid_is_alive(pid: u32) -> bool {
    // Signal 0 performs error checking without sending a signal.
    if unsafe { libc::kill(pid as i32, 0) } == 0 {
        return true;
    }
    // EPERM means the process EXISTS but belongs to another user — we are not
    // permitted to signal it. Treating that as dead let one user's `rhebok`
    // reclaim a lock another user's live indexer was holding. Only ESRCH ("no
    // such process") actually means dead.
    std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Without `kill`, liveness cannot be probed. Returning `false` here declared
/// every lock stale, so the lock did nothing at all on these platforms;
/// returning `true` makes a crashed run require one manual lockfile deletion
/// instead of silently allowing concurrent writers.
#[cfg(not(unix))]
pub fn pid_is_alive(_pid: u32) -> bool {
    true
}
