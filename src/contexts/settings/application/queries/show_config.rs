use crate::contexts::settings::infrastructure::view;
use crate::shared::domain::dashboard_error::DashboardError;
use std::path::Path;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(transparent)]
pub struct ConfigView(pub serde_json::Value);

pub fn show_config(path: &Path) -> Result<ConfigView, DashboardError> {
    Ok(ConfigView(view::view(path)?))
}

pub(crate) fn view_after_write(path: &Path) -> Result<ConfigView, DashboardError> {
    view::view(path)
        .map(ConfigView)
        .map_err(DashboardError::internal)
}
