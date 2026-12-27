use crate::contexts::diagnostics::infrastructure::stats::{self, Stats};
use crate::shared::domain::config::Config;
use crate::shared::domain::dashboard_error::DashboardError;

pub fn show_stats(cfg: &Config) -> Result<Stats, DashboardError> {
    stats::stats(cfg)
}
