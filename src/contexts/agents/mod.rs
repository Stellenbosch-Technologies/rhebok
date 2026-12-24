mod application;
mod domain;
mod infrastructure;

pub use application::commands::connect_agent::connect_agent;
pub use application::commands::disconnect_agent::disconnect_agent;
pub use application::queries::list_agents::{list_agents, AgentList};
pub use domain::agent::{AgentId, AgentMetadata, Capabilities, ConnectOptions, Detected, Status};
pub use infrastructure::api::{self, AgentChanged, AgentRequest};
pub use infrastructure::claude_registration::{
    install_checks, register, unregister, InstallCheck, MARKETPLACE,
};
pub use infrastructure::registry::*;
pub use infrastructure::{
    claude, claude_code, claude_desktop, codex, cursor, files, gemini, hermes, hermes_plugin,
    json_config, lmstudio_plugin, plugin, prehook,
};
