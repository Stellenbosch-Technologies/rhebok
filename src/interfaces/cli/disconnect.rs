use crate::contexts::agents::AgentId;
use anyhow::Result;

#[derive(clap::Args)]
pub struct DisconnectArgs {
    #[arg(required = true)]
    agents: Vec<AgentId>,
}

pub fn run(args: DisconnectArgs) -> Result<()> {
    let DisconnectArgs { agents } = args;
    use crate::contexts::agents;
    let env = agents::AgentEnv::from_env();
    let chosen: Vec<_> = agents.iter().map(|id| agents::find(*id)).collect();
    let mut failed = 0;
    for agent in &chosen {
        match agent.disconnect(&env) {
            Ok(change) if change.is_empty() => {
                println!(
                    "{}: not connected, nothing changed",
                    agent.metadata().id.as_str()
                )
            }
            Ok(change) => {
                let mut parts: Vec<String> = change
                    .files
                    .iter()
                    .map(|f| format!("updated {}", f.display()))
                    .collect();
                parts.extend(change.notes.iter().cloned());
                println!(
                    "{}: disconnected ({})",
                    agent.metadata().id.as_str(),
                    parts.join("; ")
                );
            }
            Err(e) => {
                failed += 1;
                eprintln!("! {}: {e:#}", agent.metadata().id.as_str());
            }
        }
    }
    if failed > 0 {
        anyhow::bail!(
            "{failed} of {} agents could not be disconnected",
            chosen.len()
        );
    }
    Ok(())
}
