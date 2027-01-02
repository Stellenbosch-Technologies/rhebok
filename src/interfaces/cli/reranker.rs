use crate::contexts::embedding::reranker_server::{self as server, Outcome};
use crate::contexts::installation::reranker;
use crate::shared::domain::config::Config;
use crate::shared::infrastructure::index_paths::IndexPaths;
use anyhow::{bail, Result};
use clap::Subcommand;

#[derive(Subcommand)]
pub enum RerankerCmd {
    /// Download the reranker's model (636 MB), turn reranking on, and start its server
    Setup,
    /// Turn reranking off and stop its server; the model file stays
    Off,
}

pub fn run(what: RerankerCmd) -> Result<()> {
    match what {
        RerankerCmd::Setup => set_up(),
        RerankerCmd::Off => switch_off(),
    }
}

fn set_up() -> Result<()> {
    let config_path = Config::config_path();
    let lines = reranker::set_up(&config_path, server::find_program().as_deref(), || {
        reranker::fetch_model(&mut std::io::stderr())
    })?;
    for line in lines {
        println!("{line}");
    }
    let db = Config::db_path();
    let rerank = Config::load_from(&config_path).rerank;
    if server::health(&rerank.url) == server::Health::Down {
        let outcome = server::start(&rerank, &db);
        if !matches!(outcome, Outcome::Started { .. } | Outcome::Starting { .. }) {
            bail!("{}", outcome.advice());
        }
    }
    if !server::wait_until_ready(&rerank.url, server::SLOWEST_START) {
        bail!(
            "the reranker did not answer within {}s; read {}",
            server::SLOWEST_START.as_secs(),
            IndexPaths::of(&db).reranker_log().display()
        );
    }
    println!("server:   ready");
    Ok(())
}

fn switch_off() -> Result<()> {
    reranker::switch_off(&Config::config_path())?;
    println!("reranker: off");
    for pid in reranker::stop_servers(&Config::db_path())? {
        println!("server:   stopped (pid {pid})");
    }
    Ok(())
}
