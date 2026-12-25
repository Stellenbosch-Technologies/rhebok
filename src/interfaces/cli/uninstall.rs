use super::prompts;
use crate::contexts::agents::{self, claude};
use crate::contexts::installation::install;
use crate::contexts::installation::uninstall_rhebok;
use crate::shared::domain::config::Config;
use crate::shared::infrastructure::install_paths;
use anyhow::Result;

#[derive(clap::Args)]
pub struct UninstallArgs {
    /// Also remove the index and the config
    #[arg(long)]
    purge: bool,
    /// Do not ask before purging
    #[arg(long)]
    yes: bool,
}

pub fn run(args: UninstallArgs) -> Result<()> {
    let UninstallArgs { purge, yes } = args;
    agents::refuse_uninstall_while_blocked(&agents::AgentEnv::from_env())?;
    let paths = install_paths::Paths::from_env();
    let opts = install::UninstallOpts {
        purge,
        yes,
        claude: claude::ClaudeCli::from_env(),
        config_path: Config::config_path(),
        confirm: prompts::confirm,
    };
    let report = uninstall_rhebok(&paths, &opts)?;
    let agents = agents::disconnect_all_but_claude_code(&agents::AgentEnv::from_env());
    for l in report.lines.iter().chain(&agents.lines) {
        println!("{l}");
    }
    for w in report.warnings.iter().chain(&agents.warnings) {
        eprintln!("! {w}");
    }
    if !report.kept.is_empty() {
        println!("kept (remove with `rhebok uninstall --purge`):");
        for k in &report.kept {
            println!("  {}", k.display());
        }
    }
    Ok(())
}
