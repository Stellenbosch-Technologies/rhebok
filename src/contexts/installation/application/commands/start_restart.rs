use crate::contexts::installation::infrastructure::update_runs::{self, RestartStarted};
use crate::shared::domain::dashboard_error::DashboardError;
use crate::shared::infrastructure::install_paths::Paths;

pub fn start_restart(paths: &Paths) -> Result<RestartStarted, DashboardError> {
    update_runs::restart(paths)
}
