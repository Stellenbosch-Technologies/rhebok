use crate::contexts::agents::json_config::{McpJsonAgent, PromptHook};
use crate::contexts::agents::{
    self, Agent, AgentEnv, AgentId, AgentMetadata, Capabilities, Change, ConnectOptions, Detected,
    Status,
};
use anyhow::Result;
use std::path::{Path, PathBuf};

pub struct Gemini;

pub const HOOK_EVENT: &str = "BeforeAgent";
pub const HOOK_ARGS: &str = "hook prompt --agent gemini";
pub const HOOK_TIMEOUT_MS: u64 = 5000;

impl Gemini {
    pub fn config_file(env: &AgentEnv) -> PathBuf {
        env.home.join(".gemini/settings.json")
    }

    pub fn prompt_hook(env: &AgentEnv) -> PromptHook<'static> {
        PromptHook {
            event: HOOK_EVENT,
            command: agents::quoted_command(&env.bin_str(), HOOK_ARGS),
            marker: format!(" {HOOK_ARGS}"),
            timeout: HOOK_TIMEOUT_MS,
            name: Some("rhebok"),
        }
    }

    fn file_agent<'a>(file: &'a Path, env: &AgentEnv) -> McpJsonAgent<'a> {
        McpJsonAgent {
            file,
            extra: &[],
            hook: Some(Self::prompt_hook(env)),
        }
    }
}

impl Agent for Gemini {
    fn metadata(&self) -> &'static AgentMetadata {
        static META: AgentMetadata = AgentMetadata {
            id: AgentId::Gemini,
            name: "Gemini CLI",
            capabilities: Capabilities {
                mcp: true,
                prompt_hook: true,
                session_hook: false,
                transcripts: false,
                instructions: false,
            },
            gives: "MCP tools and context on every prompt",
            homepage: "https://github.com/google-gemini/gemini-cli",
            recommended: false,
            managed_by_install: false,
        };
        &META
    }

    fn detect(&self, env: &AgentEnv) -> Detected {
        agents::detect_by(
            env,
            &["gemini"],
            &[env.home.join(".gemini")],
            Self::config_file(env),
        )
    }

    fn status(&self, env: &AgentEnv) -> Status {
        Self::file_agent(&Self::config_file(env), env).status(env)
    }

    fn connect(&self, env: &AgentEnv, _opts: &ConnectOptions) -> Result<Change> {
        Self::file_agent(&Self::config_file(env), env).connect(env)
    }

    fn disconnect(&self, env: &AgentEnv) -> Result<Change> {
        Self::file_agent(&Self::config_file(env), env).disconnect()
    }

    fn snippet(&self, env: &AgentEnv) -> Option<String> {
        Some(agents::mcp_json_snippet(env))
    }
}
