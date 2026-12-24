use crate::contexts::installation::infrastructure::uninstall::{
    self, UninstallOpts, UninstallReport,
};
use crate::shared::infrastructure::install_paths::Paths;
use anyhow::Result;

pub fn uninstall_rhebok(paths: &Paths, opts: &UninstallOpts) -> Result<UninstallReport> {
    uninstall::uninstall(paths, opts)
}
