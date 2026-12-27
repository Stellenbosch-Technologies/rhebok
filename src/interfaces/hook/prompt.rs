use crate::contexts::agents::prehook;
use crate::contexts::retrieval;
use crate::interfaces::hook::prompt_agent::PromptAgent;
use crate::shared::domain::config::Config;
use std::io::Read;

pub(super) fn run_prompt(cfg: &Config, agent: PromptAgent) {
    let context = prompt_context(cfg, agent);
    if let Some(out) = agent.envelope(context.as_deref()) {
        println!("{out}");
    }
}

pub(super) fn session_id_of(input: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(input)
        .ok()
        .and_then(|v| v["session_id"].as_str().map(str::to_string))
}

fn prompt_context(cfg: &Config, agent: PromptAgent) -> Option<String> {
    let mut input = String::new();
    if std::io::stdin().read_to_string(&mut input).is_err() {
        return None;
    }
    if agent == PromptAgent::ClaudeCode
        && !prehook::command_hook_injects(
            cfg.prehook.injector,
            &Config::db_path(),
            session_id_of(&input).as_deref(),
        )
    {
        return None;
    }
    let prompt = agent.prompt_of(&input)?;
    let cwd = serde_json::from_str::<serde_json::Value>(&input)
        .ok()
        .and_then(|v| v["cwd"].as_str().map(std::path::PathBuf::from));
    let context = retrieval::provide_context(cfg, &prompt, cwd.as_deref());
    for note in &context.notes {
        eprintln!("{note}");
    }
    context.block
}
