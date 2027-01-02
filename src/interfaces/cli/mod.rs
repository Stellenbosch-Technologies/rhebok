mod add;
mod agents;
mod app;
mod audit_injections;
#[cfg(feature = "backup")]
mod backup;
mod bench;
mod config;
mod connect;
mod context;
mod disconnect;
mod doctor;
mod embed_setup;
mod golden;
mod index;
mod install;
mod memory;
mod project;
mod prompts;
mod reranker;
mod restart;
#[cfg(feature = "backup")]
mod restore;
mod search;
mod status;
mod uninstall;
mod update;

use crate::contexts::agents::lmstudio_plugin::{self, PluginCmd};
use crate::contexts::corpus::loaders::pdf;
use crate::contexts::embedding::local_model::serve_cmd;
use crate::contexts::embedding::onnx;
use crate::interfaces::{hook, http, mcp};
use crate::shared::domain::config::Config;
use crate::shared::infrastructure::own_binary;
use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "rhebok", version, about = "Local RAG over your knowledge base")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Open the native desktop app
    App(app::AppArgs),
    /// Index every configured source
    Index(index::IndexArgs),
    /// Search the index
    Search(search::SearchArgs),
    /// Print the context the prompt hook would inject for the prompt on stdin
    Context(context::ContextArgs),
    /// Show index size and configuration
    Status(status::StatusArgs),
    /// Check the embedding endpoint and the index agree
    Doctor,
    /// Add a single URL or file to the index
    Add(add::AddArgs),
    /// Measure recall and latency at every quality tier
    Bench(bench::BenchArgs),
    /// Read, check and change config.toml without losing its comments
    Config {
        #[command(subcommand)]
        what: config::ConfigCmd,
    },
    /// Build and check the golden set `rhebok bench` measures against
    Golden {
        #[command(subcommand)]
        what: golden::GoldenCmd,
    },
    /// Remember, list and forget lessons, facts and episodes
    Memory {
        #[command(subcommand)]
        what: memory::MemoryCmd,
    },
    /// List projects, show which one a directory belongs to, or trust a repo's project file
    Project {
        #[command(subcommand)]
        what: project::ProjectCmd,
    },
    /// Read the hook's own injection ledger: what it really put in prompts.
    ///
    /// `rhebok bench` measures retrieval against a golden set of vault notes.
    /// This measures what the hook ACTUALLY injected, which is a different
    /// question and, as of this writing, a very different answer.
    AuditInjections(audit_injections::AuditInjectionsArgs),
    /// Run the MCP server on stdio
    Mcp,
    /// Internal: hook entrypoints
    Hook {
        #[arg(value_parser = ["prompt", "session-start", "load", "mod-start"])]
        which: String,
        /// Which agent's hook envelope to read and write
        #[arg(long, value_parser = ["claude-code", "codex", "gemini"], default_value = "claude-code")]
        agent: String,
    },
    #[command(hide = true)]
    EmbedServe,
    #[command(hide = true)]
    EmbedSetup(embed_setup::EmbedSetupArgs),
    /// Serve the local web dashboard (graph, search, health)
    Dashboard {
        /// Port to bind (default: OS-assigned)
        #[arg(long)]
        port: Option<u16>,
        /// Do not open the browser
        #[arg(long)]
        no_open: bool,
    },
    /// List the coding agents rhebok can connect to, and whether each is connected
    Agents(agents::AgentsArgs),
    /// Connect rhebok to one or more agents
    Connect(connect::ConnectArgs),
    /// Remove rhebok from one or more agents' configuration
    Disconnect(disconnect::DisconnectArgs),
    /// Install rhebok into its own directory, register it with Claude Code, and offer other agents
    Install(install::InstallArgs),
    /// Install, update or inspect the LM Studio prompt plugin
    Plugin {
        #[command(subcommand)]
        command: PluginCmd,
    },
    /// Remove rhebok: the binary, the plugin, the PATH link, and every agent connection
    Uninstall(uninstall::UninstallArgs),
    /// Set up or turn off the reranker, which puts the best answers first
    Reranker {
        #[command(subcommand)]
        what: reranker::RerankerCmd,
    },
    /// Stop the running dashboard and any running index, then start them again on the installed binary
    Restart,
    /// Fetch the latest release, verify it, and let it install itself
    Update(update::UpdateArgs),
    /// Back up the config, the golden set, the memory store, and the index; no subcommand runs one backup
    #[cfg(feature = "backup")]
    Backup {
        #[command(subcommand)]
        action: Option<backup::BackupAction>,
    },
    /// Restore the config, the golden set, the memory store, and optionally the index, from a backup
    #[cfg(feature = "backup")]
    Restore(restore::RestoreArgs),
}

pub fn run() -> Result<()> {
    own_binary::remember();
    let cli = Cli::parse();
    let cfg = Config::load();

    // Before the match, because every arm below can reach a loader and some of
    // them spawn threads: `Cmd::Mcp` builds a multi-thread runtime and
    // `Cmd::Hook` spawns the embedder warm-up. `std::env::set_var` is only
    // sound while this process is single-threaded, and this is the last point
    // at which it is. See `resolve_ocr_libraries`.
    pdf::resolve_ocr_libraries();
    if matches!(&cli.cmd, Cmd::Install(args) if args.wants_local_embedding())
        || matches!(&cli.cmd, Cmd::EmbedSetup(_))
    {
        let mut local = cfg.clone();
        local.embed.backend = crate::shared::domain::config::EmbedBackend::Local;
        onnx::resolve_runtime_path(&local);
    } else {
        onnx::resolve_runtime_path(&cfg);
    }

    match cli.cmd {
        Cmd::App(args) => app::run(args),
        Cmd::Index(args) => index::run(&cfg, args),
        Cmd::Search(args) => search::run(&cfg, args),
        Cmd::Context(args) => context::run(&cfg, args),
        Cmd::Status(args) => status::run(&cfg, args),
        Cmd::Doctor => doctor::run(&cfg),
        Cmd::Add(args) => add::run(&cfg, args),
        Cmd::Bench(args) => bench::run(&cfg, args),
        Cmd::Config { what } => config::run(what),
        Cmd::Golden { what } => golden::run(&cfg, what),
        Cmd::Memory { what } => memory::run(&cfg, what),
        Cmd::Project { what } => project::run(&cfg, what),
        Cmd::AuditInjections(args) => audit_injections::run(args),
        Cmd::Mcp => mcp::serve(cfg),
        Cmd::Hook { which, agent } => {
            hook::run_for(
                &which,
                hook::PromptAgent::parse(&agent).unwrap_or(hook::PromptAgent::ClaudeCode),
                &cfg,
            );
            Ok(())
        }
        Cmd::EmbedServe => std::process::exit(serve_cmd::run(&cfg)),
        Cmd::EmbedSetup(args) => embed_setup::run(&cfg, args),
        Cmd::Dashboard { port, no_open } => {
            http::serve(port, !no_open)?;
            Ok(())
        }
        Cmd::Agents(args) => agents::run(args),
        Cmd::Connect(args) => connect::run(args),
        Cmd::Disconnect(args) => disconnect::run(args),
        Cmd::Install(args) => install::run(cfg, args),
        Cmd::Plugin { command } => std::process::exit(lmstudio_plugin::run(command)?),
        Cmd::Uninstall(args) => uninstall::run(args),
        Cmd::Reranker { what } => reranker::run(what),
        Cmd::Restart => restart::run(),
        Cmd::Update(args) => update::run(args),
        #[cfg(feature = "backup")]
        Cmd::Backup { action } => backup::run(&cfg, action),
        #[cfg(feature = "backup")]
        Cmd::Restore(args) => restore::run(&cfg, args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hook_agent(args: &str) -> crate::interfaces::hook::PromptAgent {
        let argv = std::iter::once("rhebok").chain(args.split_whitespace());
        let Cmd::Hook { agent, .. } = Cli::try_parse_from(argv).unwrap().cmd else {
            panic!("`{args}` is not a hook command");
        };
        crate::interfaces::hook::PromptAgent::parse(&agent)
            .unwrap_or_else(|| panic!("`{args}` names agent `{agent}`, which has no hook envelope"))
    }

    #[test]
    fn every_hook_command_rhebok_writes_resolves_to_its_agents_envelope() {
        use crate::contexts::agents::{codex, gemini};
        use crate::interfaces::hook::PromptAgent;
        assert_eq!(hook_agent(codex::HOOK_ARGS), PromptAgent::Codex);
        assert_eq!(hook_agent(gemini::HOOK_ARGS), PromptAgent::Gemini);

        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("plugin/hooks/hooks.json");
        let doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let commands: Vec<&str> = doc["hooks"]
            .as_object()
            .unwrap()
            .values()
            .flat_map(|group| group.as_array().unwrap())
            .flat_map(|item| item["hooks"].as_array().unwrap())
            .map(|hook| hook["command"].as_str().unwrap())
            .collect();
        assert!(!commands.is_empty(), "plugin hooks.json has no commands");
        for command in commands {
            let (_launcher, args) = command.split_once(' ').unwrap();
            assert_eq!(hook_agent(args), PromptAgent::ClaudeCode, "{command}");
        }
    }
}
