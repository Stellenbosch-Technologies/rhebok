use anyhow::Result;

#[derive(clap::Args)]
pub struct AgentsArgs {
    /// Print the listing as JSON
    #[arg(long)]
    json: bool,
}

pub fn run(args: AgentsArgs) -> Result<()> {
    let AgentsArgs { json } = args;
    use crate::contexts::agents;
    let env = agents::AgentEnv::from_env();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&agents::api::list(&env))?
        );
        return Ok(());
    }
    println!(
        "{:<16} {:<22} {:<16} CAPABILITIES",
        "AGENT", "DETECTED", "STATUS"
    );
    let mut reasons = Vec::new();
    for agent in agents::all() {
        let detected = agent.detect(&env);
        let status = agent.status(&env);
        let seen = match (&detected.installed, &detected.version) {
            (true, Some(v)) => format!("yes ({})", v.split_whitespace().next().unwrap_or(v)),
            (true, None) => "yes".to_string(),
            (false, _) => "no".to_string(),
        };
        println!(
            "{:<16} {:<22} {:<16} {}",
            agent.metadata().id.as_str(),
            seen,
            status.state().replace('_', " "),
            agent.metadata().capabilities.names().join(", ")
        );
        if let Some(r) = status.reason() {
            reasons.push(format!("  {}: {r}", agent.metadata().id.as_str()));
        }
    }
    for r in reasons {
        println!("{r}");
    }
    Ok(())
}
