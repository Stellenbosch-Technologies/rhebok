use std::path::{Path, PathBuf};

pub fn schedule_executable(installed: &Path, running: PathBuf) -> PathBuf {
    if installed.is_file() {
        installed.to_path_buf()
    } else {
        running
    }
}
