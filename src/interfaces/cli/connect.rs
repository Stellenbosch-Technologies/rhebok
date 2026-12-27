use crate::contexts::agents::AgentId;
use anyhow::Result;
use clap::ValueEnum;

#[derive(clap::Args)]
pub struct ConnectArgs {
    agents: Vec<AgentId>,
    /// Add a marked guidance block where the agent supports instructions
    #[arg(long)]
    instructions: bool,
    /// Connect every agent found on this machine
    #[arg(long, conflicts_with = "agents")]
    all_detected: bool,
    /// Print a config snippet instead of writing anything: an agent id, `mcp-json` or `codex-toml`
    #[arg(long, value_name = "TARGET", value_parser = parse_print_target, conflicts_with_all = ["agents", "all_detected", "instructions"])]
    print: Option<PrintTarget>,
}

#[derive(Debug, Clone, Copy)]
enum PrintTarget {
    McpJson,
    CodexToml,
    Agent(AgentId),
}

fn parse_print_target(value: &str) -> Result<PrintTarget, String> {
    match value {
        "mcp-json" => Ok(PrintTarget::McpJson),
        "codex-toml" => Ok(PrintTarget::CodexToml),
        _ => <AgentId as ValueEnum>::from_str(value, false)
            .map(PrintTarget::Agent)
            .map_err(|_| {
                format!(
                    "unknown agent `{value}`; expected `mcp-json`, `codex-toml` or an agent id: {}",
                    crate::contexts::agents::ids().join(", ")
                )
            }),
    }
}
pub fn run(args: ConnectArgs) -> Result<()> {
    let ConnectArgs {
        agents,
        instructions,
        all_detected,
        print,
    } = args;
    use crate::contexts::agents;
    let env = agents::AgentEnv::from_env();
    if let Some(target) = print {
        let text = match target {
            PrintTarget::McpJson => agents::mcp_json_snippet(&env),
            PrintTarget::CodexToml => agents::codex_toml_snippet(&env),
            PrintTarget::Agent(id) => agents::find(id).snippet(&env).unwrap_or_default(),
        };
        print!("{text}");
        return Ok(());
    }
    let chosen: Vec<Box<dyn agents::Agent>> = if all_detected {
        agents::all()
            .into_iter()
            .filter(|a| a.detect(&env).installed)
            .collect()
    } else if agents.is_empty() {
        anyhow::bail!(
            "name at least one agent ({}), or pass --all-detected",
            agents::ids().join(", ")
        );
    } else {
        agents.iter().map(|id| agents::find(*id)).collect()
    };
    let supporters = agents::instructions_supporters().join(", ");
    let mut failed = 0;
    for agent in &chosen {
        let opts = agents::ConnectOptions {
            instructions: instructions && agent.metadata().capabilities.instructions,
        };
        if instructions && !agent.metadata().capabilities.instructions && !all_detected {
            eprintln!(
                "! {}: --instructions applies to: {supporters}; ignored",
                agent.metadata().id.as_str()
            );
        }
        match agents::connect(agent.as_ref(), &env, &opts) {
            Ok(change) => println!("{}", agents::describe(agent.as_ref(), &change)),
            Err(e) => {
                failed += 1;
                eprintln!("! {}: {e:#}", agent.metadata().id.as_str());
            }
        }
    }
    if chosen.is_empty() {
        println!("no agents detected");
    }
    if failed > 0 {
        anyhow::bail!("{failed} of {} agents could not be connected", chosen.len());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn print_targets_do_not_collide_with_agent_ids() {
        assert!(matches!(
            parse_print_target("mcp-json"),
            Ok(PrintTarget::McpJson)
        ));
        assert!(matches!(
            parse_print_target("codex-toml"),
            Ok(PrintTarget::CodexToml)
        ));
        for id in AgentId::value_variants() {
            assert_ne!(id.as_str(), "mcp-json");
            assert_ne!(id.as_str(), "codex-toml");
        }
    }

    #[test]
    fn an_unknown_print_target_names_every_agent_id() {
        let Err(message) = parse_print_target("claude") else {
            panic!("`claude` is not a print target");
        };
        for id in AgentId::value_variants() {
            assert!(message.contains(id.as_str()), "{message}");
        }
    }
}
