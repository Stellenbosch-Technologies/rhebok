use crate::contexts::agents::{self, InstallCheck};
use crate::shared::domain::text::install_command;
use std::path::Path;

pub fn servers_left_on_the_previous_binary(pids: &[u32]) -> Option<String> {
    let listed = pids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let (servers, they, each) = match pids.len() {
        0 => return None,
        1 => (
            format!("1 running `rhebok mcp` server (pid {listed})"),
            "it was not stopped and still runs",
            "its agent",
        ),
        n => (
            format!("{n} running `rhebok mcp` servers (pids {listed})"),
            "they were not stopped and still run",
            "each agent",
        ),
    };
    Some(format!(
        "{servers} started before this install: {they} the previous binary. To load this \
         one, reconnect the rhebok MCP server from {each} or start a new agent session"
    ))
}

pub fn next_steps(config: &Path, warnings: usize) -> String {
    let opening = match warnings {
        0 => "Installed. Two things left, and only you can do them:".to_string(),
        1 => "Installed, but read the line marked ! above: it names something that is not \
              set up yet. Then two things are left, and only you can do them:"
            .to_string(),
        n => format!(
            "Installed, but read the {n} lines marked ! above: they name what is not set up \
             yet. Then two things are left, and only you can do them:"
        ),
    };
    format!(
        "\n{opening}\n\n  1. add your notes to  sources  in {}\n  2. run  rhebok index\n\nThen restart Claude Code so the plugin loads.",
        config.display()
    )
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Fix {
    Connect { agent: &'static str },
    Command { command: String },
    Manual { text: String },
}

pub fn fix_for(check: &InstallCheck, exe: &Path, claude_available: bool) -> Option<Fix> {
    if check.ok {
        return None;
    }
    Some(match check.name {
        "plugin" | "marketplace" | "registration" if claude_available => Fix::Connect {
            agent: agents::AgentId::ClaudeCode.as_str(),
        },
        "claude" => Fix::Manual {
            text: "install Claude Code (https://claude.com/claude-code), then connect it here"
                .to_string(),
        },
        _ => Fix::Command {
            command: install_command(exe),
        },
    })
}
