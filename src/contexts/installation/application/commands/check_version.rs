use crate::contexts::installation::infrastructure::version::{self, Version};
use crate::shared::domain::dashboard_error::DashboardError;

pub fn check_version(refresh: bool) -> Result<Version, DashboardError> {
    version::version(refresh)
}
