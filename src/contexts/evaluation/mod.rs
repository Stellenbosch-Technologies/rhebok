mod application;
mod domain;
mod infrastructure;

pub use infrastructure::{audit, footprint, synthetic};

pub mod bench {
    pub use super::application::commands::run_bench::*;
    pub use super::domain::bench_report::*;
    pub use super::domain::comparability::*;
    pub use super::domain::first_result::*;
    pub use super::domain::golden_set::*;
    pub use super::domain::hubs::*;
    pub use super::domain::origins::*;
    pub use super::domain::recall::*;
    pub use super::domain::threshold::*;
    pub use super::domain::trade_off::*;
    pub use super::infrastructure::golden_file::golden_path;
    pub use super::infrastructure::measure_hubs::*;
    pub use super::infrastructure::measure_memory::*;
    pub use super::infrastructure::measure_several::*;
    pub use super::infrastructure::report_file::*;
}

pub mod golden {
    pub use super::application::commands::start_golden_set::init;
    pub use super::application::queries::check_golden_set::check;
    pub use super::domain::golden_check::*;
    pub use super::domain::starter_set::*;
    pub use super::infrastructure::corpus_view::{corpus_view, init_path};
}
