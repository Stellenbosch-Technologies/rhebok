mod application;
mod domain;
mod infrastructure;

pub use application::commands::check_version::*;
pub use application::commands::install_rhebok::*;
pub use application::commands::restart_rhebok::*;
pub use application::commands::set_up_local_embedding::*;
pub use application::commands::start_local_setup::*;
pub use application::commands::start_restart::*;
pub use application::commands::start_update::*;
pub use application::commands::uninstall_rhebok::*;
pub use application::commands::update_rhebok::*;
pub use application::queries::show_local_setup::*;
pub use application::queries::test_embedding::*;
pub use domain::consent::answer_is_yes;
pub use infrastructure::{
    app, download, embed_setup, local, migrate, model, ollama, release, reranker, restart, update,
    update_runs, version,
};

pub mod install {
    pub use super::infrastructure::advice::*;
    pub use super::infrastructure::install::*;
    pub use super::infrastructure::place_binary::*;
    pub use super::infrastructure::uninstall::*;
}
