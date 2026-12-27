mod application;
mod infrastructure;

pub use application::queries::check_health::*;
pub use application::queries::show_graph::*;
pub use application::queries::show_installation::*;
pub use application::queries::show_stats::*;
pub use application::queries::show_status::*;
pub use infrastructure::{doctor, graph, stats};

pub mod status {
    pub use super::infrastructure::status_report::*;
}
