use crate::contexts::installation::infrastructure::update_runs::{self, UpdateStarted};
use crate::shared::domain::dashboard_error::DashboardError;
use crate::shared::infrastructure::install_paths::Paths;
use std::path::Path;

pub fn start_update(paths: &Paths, cli: &Path) -> Result<UpdateStarted, DashboardError> {
    update_runs::start(paths, cli)
}
