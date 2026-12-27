const LOG_ROTATE_LIMIT: u64 = 10 * 1024 * 1024;

fn rotate_log_if_large(log: &std::path::Path) {
    let Ok(meta) = std::fs::metadata(log) else {
        return;
    };
    if meta.len() < LOG_ROTATE_LIMIT {
        return;
    }
    let _ = std::fs::rename(log, log.with_extension("log.1"));
}

pub(crate) fn open_log_for_append(log: &std::path::Path) -> std::io::Result<std::fs::File> {
    rotate_log_if_large(log);
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
}
