use crate::contexts::installation::restart_rhebok;
use crate::shared::infrastructure::install_paths;
use anyhow::Result;

pub fn run() -> Result<()> {
    let paths = install_paths::Paths::from_env();
    restart_rhebok(&paths, &mut std::io::stdout())?;
    Ok(())
}
