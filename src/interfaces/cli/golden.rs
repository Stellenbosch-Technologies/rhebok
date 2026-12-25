use crate::contexts::evaluation::golden;
use crate::shared::domain::config::Config;
use anyhow::Result;
use clap::Subcommand;

#[derive(Subcommand)]
pub enum GoldenCmd {
    /// Write a starter golden set, seeded with real documents from your index
    Init {
        /// Overwrite an existing golden set. It may be your only copy.
        #[arg(long)]
        force: bool,
    },
    /// Report every problem in the golden set; exit non-zero if any are errors
    Check,
}

pub fn run(cfg: &Config, what: GoldenCmd) -> Result<()> {
    match what {
        GoldenCmd::Init { force } => init(cfg, force),
        GoldenCmd::Check => check(cfg),
    }
}

fn init(cfg: &Config, force: bool) -> Result<()> {
    golden::init(cfg, force)
}

fn check(cfg: &Config) -> Result<()> {
    golden::check(cfg)
}
