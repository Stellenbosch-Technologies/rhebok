use crate::contexts::diagnostics::infrastructure::graph::{self, Graph};
use crate::shared::domain::config::Config;
use crate::shared::domain::dashboard_error::DashboardError;

pub fn show_graph(cfg: &Config, min_docs: u32) -> Result<Graph, DashboardError> {
    graph::graph(cfg, min_docs)
}
