use crate::contexts::installation::infrastructure::embed_setup::{self, LocalSetupStarted};
use crate::shared::domain::dashboard_error::DashboardError;
use std::path::Path;

pub fn start_local_setup(
    db: &Path,
    config_path: &Path,
    cli: &Path,
) -> Result<LocalSetupStarted, DashboardError> {
    embed_setup::start_local_setup(db, config_path, cli)
}
