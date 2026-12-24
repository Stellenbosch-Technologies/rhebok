use crate::contexts::diagnostics::infrastructure::gather_status;
use crate::contexts::diagnostics::infrastructure::status_report::StatusReport;
use crate::shared::domain::config::Config;

pub fn show_status(cfg: &Config) -> StatusReport {
    gather_status::gather(cfg)
}
