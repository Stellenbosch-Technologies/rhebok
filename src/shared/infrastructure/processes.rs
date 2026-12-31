use std::path::Path;

/// Is a process with this pid running?
///
/// Errs toward "alive": a false negative steals the lock from a running
/// indexer, which is the failure this whole mechanism exists to prevent, while
/// a false positive only makes the next run skip.
#[cfg(unix)]
pub fn pid_is_alive(pid: u32) -> bool {
    if is_our_own(pid) {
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

#[cfg(unix)]
fn is_our_own(pid: u32) -> bool {
    // Signal 0 performs error checking without sending a signal.
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

#[cfg(not(unix))]
fn is_our_own(_pid: u32) -> bool {
    true
}

fn is_rhebok(program: &str) -> bool {
    Path::new(program)
        .file_name()
        .is_some_and(|name| name == "rhebok")
}

pub fn runs(argv: &[String], subcommand: &str) -> bool {
    argv.first().is_some_and(|exe| is_rhebok(exe))
        && argv.get(1).map(String::as_str) == Some(subcommand)
}

pub fn belongs_to_another_program(pid: u32) -> bool {
    pid != std::process::id() && program_of(pid).is_some_and(|program| !is_rhebok(&program))
}

fn program_of(pid: u32) -> Option<String> {
    argv_of(pid)
        .and_then(|argv| argv.into_iter().next())
        .or_else(|| program_of_a_process_we_may_not_ask(pid))
}

#[cfg(target_os = "linux")]
fn program_of_a_process_we_may_not_ask(pid: u32) -> Option<String> {
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(name.trim_end().to_string())
}

#[cfg(target_os = "macos")]
fn program_of_a_process_we_may_not_ask(pid: u32) -> Option<String> {
    let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let length = unsafe {
        libc::proc_pidpath(
            pid as libc::c_int,
            path.as_mut_ptr().cast(),
            path.len() as u32,
        )
    };
    path.truncate(usize::try_from(length).ok().filter(|n| *n > 0)?);
    Some(String::from_utf8_lossy(&path).into_owned())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn program_of_a_process_we_may_not_ask(_pid: u32) -> Option<String> {
    None
}

pub fn pid_runs(pid: u32, subcommand: &str) -> bool {
    match argv_of(pid) {
        Some(argv) => runs(&argv, subcommand),
        None => is_our_own(pid),
    }
}

#[cfg(target_os = "linux")]
pub fn argv_of(pid: u32) -> Option<Vec<String>> {
    let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let args: Vec<String> = raw
        .split(|b| *b == 0)
        .filter(|a| !a.is_empty())
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect();
    (!args.is_empty()).then_some(args)
}

#[cfg(target_os = "macos")]
pub fn argv_of(pid: u32) -> Option<Vec<String>> {
    let mut argmax: libc::c_int = 0;
    let mut size = std::mem::size_of::<libc::c_int>();
    let mut mib = [libc::CTL_KERN, libc::KERN_ARGMAX];
    let read_max = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            2,
            (&mut argmax as *mut libc::c_int).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if read_max != 0 || argmax <= 0 {
        return None;
    }
    let mut buf = vec![0u8; argmax as usize];
    let mut size = buf.len();
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as libc::c_int];
    let read_args = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if read_args != 0 {
        return None;
    }
    buf.truncate(size);
    parse_procargs2(&buf)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn argv_of(_pid: u32) -> Option<Vec<String>> {
    None
}

pub fn parse_procargs2(buf: &[u8]) -> Option<Vec<String>> {
    let argc = i32::from_ne_bytes(buf.get(..4)?.try_into().ok()?);
    let argc = usize::try_from(argc).ok().filter(|n| *n > 0)?;
    let rest = &buf[4..];
    let exec_path_end = rest.iter().position(|b| *b == 0)?;
    let mut rest = &rest[exec_path_end..];
    while rest.first() == Some(&0) {
        rest = &rest[1..];
    }
    let args: Vec<String> = rest
        .split(|b| *b == 0)
        .take(argc)
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect();
    (args.len() == argc).then_some(args)
}
