use crate::contexts::embedding::local_model::{files, socket};
use crate::contexts::installation::set_up_local_embedding;
use crate::contexts::installation::{embed_setup, local};
use crate::shared::domain::config::Config;
use anyhow::Result;

#[derive(clap::Args)]
pub struct EmbedSetupArgs {
    #[arg(long)]
    outcome_file: Option<std::path::PathBuf>,
}

pub fn run(cfg: &Config, args: EmbedSetupArgs) -> Result<()> {
    let EmbedSetupArgs { outcome_file } = args;
    let run = outcome_file
        .as_deref()
        .map(embed_setup::begin_setup_run)
        .transpose()?;
    let report = set_up_local_embedding(
        &Config::config_path(),
        cfg.embed.remote.is_some() || cfg.embed.remote_error.is_some(),
        &socket::socket_path(),
        || local::runtime_ready(cfg.pdf.ort_dylib_path.as_deref()),
        |out| local::fetch_model(files::HF_BASE, &files::model_dir(), &files::FILES, out),
        &mut std::io::stderr(),
    );
    if let Some(run) = run {
        run.finish(&report);
    }
    let report = report?;
    for line in &report.lines {
        println!("{line}");
    }
    for warning in &report.warnings {
        eprintln!("! {warning}");
    }
    Ok(())
}
