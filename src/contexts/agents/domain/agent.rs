use clap::ValueEnum;
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "kebab-case")]
pub enum AgentId {
    ClaudeCode,
    Codex,
    ClaudeDesktop,
    Cursor,
    Gemini,
    Hermes,
}

impl AgentId {
    pub fn as_str(self) -> &'static str {
        match self {
            AgentId::ClaudeCode => "claude-code",
            AgentId::Codex => "codex",
            AgentId::ClaudeDesktop => "claude-desktop",
            AgentId::Cursor => "cursor",
            AgentId::Gemini => "gemini",
            AgentId::Hermes => "hermes",
        }
    }

    pub fn parse(id: &str) -> Option<AgentId> {
        AgentId::value_variants()
            .iter()
            .copied()
            .find(|known| known.as_str() == id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Detected {
    pub installed: bool,
    pub version: Option<String>,
    pub config_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Connected,
    NotConnected,
    Stale(String),
    Broken(String),
}

impl Status {
    pub fn state(&self) -> &'static str {
        match self {
            Status::Connected => "connected",
            Status::NotConnected => "not_connected",
            Status::Stale(_) => "stale",
            Status::Broken(_) => "broken",
        }
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            Status::Stale(r) | Status::Broken(r) => Some(r),
            _ => None,
        }
    }

    pub fn label(&self) -> String {
        match self.reason() {
            Some(r) => format!("{}: {r}", self.state().replace('_', " ")),
            None => self.state().replace('_', " "),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Capabilities {
    pub mcp: bool,
    pub prompt_hook: bool,
    pub session_hook: bool,
    pub transcripts: bool,
    pub instructions: bool,
}

impl Capabilities {
    pub fn names(&self) -> Vec<&'static str> {
        [
            (self.mcp, "mcp"),
            (self.prompt_hook, "prompt hook"),
            (self.session_hook, "session hook"),
            (self.transcripts, "transcripts"),
            (self.instructions, "instructions"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AgentMetadata {
    pub id: AgentId,
    pub name: &'static str,
    pub capabilities: Capabilities,
    pub gives: &'static str,
    pub homepage: &'static str,
    pub recommended: bool,
    pub managed_by_install: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ConnectOptions {
    pub instructions: bool,
}
