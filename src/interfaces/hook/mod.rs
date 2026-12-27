mod embedder_start;
mod load;
mod mod_start;
mod prompt;
mod prompt_agent;
mod session_payload;
mod session_start;
mod update_check;

pub use prompt_agent::PromptAgent;
pub use session_start::{session_start_decision, SessionStart};
pub use update_check::update_notice;

use crate::interfaces::hook::load::run_load;
use crate::interfaces::hook::mod_start::run_mod_start;
use crate::interfaces::hook::prompt::run_prompt;
use crate::interfaces::hook::session_start::run_session_start;
use crate::shared::domain::config::Config;

pub fn run(which: &str, cfg: &Config) {
    run_for(which, PromptAgent::ClaudeCode, cfg)
}

pub fn run_for(which: &str, agent: PromptAgent, cfg: &Config) {
    match which {
        "prompt" => run_prompt(cfg, agent),
        "mod-start" => run_mod_start(cfg),
        "session-start" => run_session_start(cfg),
        "load" => run_load(cfg),
        _ => {}
    }
}
