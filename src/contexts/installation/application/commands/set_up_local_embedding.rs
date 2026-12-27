use crate::contexts::installation::infrastructure::install::InstallReport;
use crate::contexts::installation::infrastructure::local;
use anyhow::Result;
use std::io::Write;
use std::path::Path;

pub fn set_up_local_embedding(
    config_path: &Path,
    remote: bool,
    socket: &Path,
    runtime: impl FnOnce() -> Result<()>,
    fetch: impl FnOnce(&mut dyn Write) -> Result<String>,
    out: &mut dyn Write,
) -> Result<InstallReport> {
    local::set_up(config_path, remote, socket, runtime, fetch, out)
}
