use crate::contexts::diagnostics::show_status;
use crate::shared::domain::config::Config;
use anyhow::Result;

#[derive(clap::Args)]
pub struct StatusArgs {
    /// Print the report as one JSON object
    #[arg(long)]
    json: bool,
}

pub fn run(cfg: &Config, args: StatusArgs) -> Result<()> {
    let StatusArgs { json } = args;
    let report = show_status(cfg);
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{}", report.text());
    }
    Ok(())
}
