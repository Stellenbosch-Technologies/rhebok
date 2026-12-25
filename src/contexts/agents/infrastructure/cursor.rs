use crate::contexts::agents::json_config::McpJsonAgent;
use crate::contexts::agents::{
    self, Agent, AgentEnv, AgentId, AgentMetadata, Capabilities, Change, ConnectOptions, Detected,
    Status,
};
use anyhow::Result;
use std::path::{Path, PathBuf};

pub struct Cursor;

pub const EXTRA: [(&str, &str); 1] = [("type", "stdio")];

impl Cursor {
    pub fn config_file(env: &AgentEnv) -> PathBuf {
        env.home.join(".cursor/mcp.json")
    }

    fn file_agent(file: &Path) -> McpJsonAgent<'_> {
        McpJsonAgent {
            file,
            extra: &EXTRA,
            hook: None,
        }
    }
}

impl Agent for Cursor {
    fn metadata(&self) -> &'static AgentMetadata {
        static META: AgentMetadata = AgentMetadata {
            id: AgentId::Cursor,
            name: "Cursor",
            capabilities: Capabilities {
                mcp: true,
                prompt_hook: false,
                session_hook: false,
                transcripts: false,
                instructions: false,
            },
            gives: "rhebok's MCP tools in the editor's agent",
            homepage: "https://cursor.com",
            recommended: false,
            managed_by_install: false,
        };
        &META
    }

    fn detect(&self, env: &AgentEnv) -> Detected {
        agents::detect_by(
            env,
            &["cursor", "cursor-agent"],
            &[env.home.join(".cursor")],
            Self::config_file(env),
        )
    }

    fn status(&self, env: &AgentEnv) -> Status {
        Self::file_agent(&Self::config_file(env)).status(env)
    }

    fn connect(&self, env: &AgentEnv, _opts: &ConnectOptions) -> Result<Change> {
        Self::file_agent(&Self::config_file(env)).connect(env)
    }

    fn disconnect(&self, env: &AgentEnv) -> Result<Change> {
        Self::file_agent(&Self::config_file(env)).disconnect()
    }

    fn snippet(&self, env: &AgentEnv) -> Option<String> {
        Some(agents::mcp_json_snippet(env))
    }
}
