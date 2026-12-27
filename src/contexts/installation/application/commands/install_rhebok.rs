use crate::contexts::installation::infrastructure::install::{self, InstallOpts, InstallReport};
use crate::shared::infrastructure::install_paths::Paths;
use anyhow::Result;

pub fn install_rhebok(paths: &Paths, opts: &InstallOpts) -> Result<InstallReport> {
    install::install(paths, opts)
}
