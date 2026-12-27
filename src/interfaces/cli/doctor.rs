use crate::contexts::diagnostics::check_health;
use crate::contexts::retrieval;
use crate::shared::domain::config::Config;
use anyhow::Result;

pub fn run(cfg: &Config) -> Result<()> {
    if !check_health(cfg, retrieval::ready_for_cli)? {
        std::process::exit(1);
    }
    Ok(())
}
