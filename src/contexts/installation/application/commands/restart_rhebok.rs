use crate::contexts::installation::infrastructure::restart;
use crate::shared::infrastructure::install_paths::Paths;
use anyhow::Result;
use std::io::Write;

pub fn restart_rhebok(paths: &Paths, out: &mut impl Write) -> Result<()> {
    restart::restart(paths, out)
}
