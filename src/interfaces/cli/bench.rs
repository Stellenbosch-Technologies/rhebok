use crate::contexts::evaluation::{bench, synthetic};
use crate::shared::domain::config::Config;
use anyhow::Result;

#[derive(clap::Args)]
pub struct BenchArgs {
    #[arg(long)]
    no_graph: bool,
    #[arg(
        long,
        conflicts_with = "synthetic",
        help = "Keep the sessions that quote a golden query instead of leaving them out"
    )]
    keep_footprint: bool,
    /// Measure one project: only its golden cases, searched inside its scope
    #[arg(long, conflicts_with = "synthetic")]
    project: Option<String>,
    #[arg(
        long,
        value_name = "CHUNKS",
        conflicts_with = "no_graph",
        help = "Build a synthetic pack of this many chunks and time it, without Ollama"
    )]
    synthetic: Option<usize>,
    #[arg(long, default_value_t = 0, requires = "synthetic")]
    seed: u64,
    #[arg(
        long,
        value_name = "DIR",
        requires = "synthetic",
        conflicts_with = "reuse",
        help = "Leave the synthetic index here, laid out as a live index directory"
    )]
    out: Option<std::path::PathBuf>,
    #[arg(
        long,
        value_name = "DIR",
        requires = "synthetic",
        conflicts_with = "out",
        help = "Skip the build and query an index a matching --out already wrote at the same chunks and seed"
    )]
    reuse: Option<std::path::PathBuf>,
    #[arg(long, requires = "synthetic")]
    json: bool,
}

pub fn run(cfg: &Config, args: BenchArgs) -> Result<()> {
    let BenchArgs {
        no_graph,
        keep_footprint,
        project,
        synthetic,
        seed,
        out,
        reuse,
        json,
    } = args;
    if let Some(chunks) = synthetic {
        let report = match reuse {
            Some(dir) => synthetic::run_reuse(cfg, chunks, seed, &dir)?,
            None => synthetic::run(cfg, chunks, seed, out.as_deref())?,
        };
        if json {
            println!("{}", serde_json::to_string_pretty(&report)?);
        } else {
            print!("{}", synthetic::render(&report));
        }
        return Ok(());
    }
    bench::run(cfg, no_graph, keep_footprint, project.as_deref())?;
    Ok(())
}
