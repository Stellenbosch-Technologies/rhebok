mod application;
mod domain;
mod infrastructure;

pub use application::commands::change_settings::*;
pub use application::commands::save_config::*;
pub use application::commands::set_embed_endpoint::*;
pub use application::queries::check_config::*;
pub use application::queries::show_config::*;
pub use domain::schema;
pub use infrastructure::{edit, view};

pub mod check {
    pub use super::infrastructure::check::*;
    pub use super::infrastructure::ranges::*;
}
