use crate::contexts::corpus::loaders::transcript;
use crate::contexts::embedding;
use crate::contexts::memory::{
    shared_bulk_embedder, ymd, DistillPending, DistillPendingHandler, DistillReport,
    DistillSession, DistillSessionHandler, ExportMemoriesHandler, ExportRow, Filter, ForgetMemory,
    ForgetMemoryHandler, ImportMemories, ImportMemoriesHandler, ListMemoriesHandler, MemoryKind,
    MemoryReader, MemoryRepository, Origin, Outcome, PromoteMemory, PromoteMemoryHandler,
    RebuildMemoriesHandler, SaveMemory, SaveMemoryHandler,
};
use crate::shared::domain::config::Config;
use crate::shared::domain::session_agent;
use anyhow::Result;
use clap::Subcommand;

#[derive(Subcommand)]
pub enum MemoryCmd {
    /// Save a memory. Text is the remaining arguments.
    Add {
        /// lesson, fact or episode
        #[arg(long, default_value = "lesson")]
        kind: String,
        /// Scope to this project directory (default: the current directory)
        #[arg(long, conflicts_with = "global")]
        project: Option<std::path::PathBuf>,
        /// Apply everywhere, not only in the current project
        #[arg(long)]
        global: bool,
        #[arg(long)]
        title: Option<String>,
        text: Vec<String>,
    },
    /// List memories, newest first
    List {
        #[arg(long)]
        kind: Option<String>,
        #[arg(long)]
        project: Option<std::path::PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Delete a memory by id (a unique prefix is enough)
    Forget { id: String },
    /// Make a project memory global, so it applies in every project
    Promote { id: String },
    /// Distill episodes from finished session transcripts
    Distill {
        /// Drain every pending session, not just one
        #[arg(long)]
        all: bool,
        /// Distill exactly this transcript
        #[arg(long)]
        session: Option<std::path::PathBuf>,
    },
    /// Re-embed every memory with the configured model and republish
    Rebuild,
    /// Write every memory as JSON lines
    Export {
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// Read JSON lines written by export and save each as a memory
    Import { file: std::path::PathBuf },
}

pub fn run(cfg: &Config, what: MemoryCmd) -> Result<()> {
    match what {
        MemoryCmd::Add {
            kind,
            project,
            global,
            title,
            text,
        } => add(cfg, kind, project, global, title, text),
        MemoryCmd::List {
            kind,
            project,
            json,
        } => list(cfg, kind, project, json),
        MemoryCmd::Forget { id } => forget(cfg, id),
        MemoryCmd::Promote { id } => promote(cfg, id),
        MemoryCmd::Distill { all, session } => distill(cfg, all, session),
        MemoryCmd::Export { out } => export(cfg, out),
        MemoryCmd::Import { file } => import(cfg, file),
        MemoryCmd::Rebuild => rebuild(cfg),
    }
}

fn add(
    cfg: &Config,
    kind: String,
    project: Option<std::path::PathBuf>,
    global: bool,
    title: Option<String>,
    text: Vec<String>,
) -> Result<()> {
    let kind = MemoryKind::parse(&kind)
        .ok_or_else(|| anyhow::anyhow!("--kind must be lesson, fact or episode"))?;
    let project = match (global, project) {
        (true, _) => None,
        (false, Some(p)) => Some(p),
        (false, None) => Some(std::env::current_dir()?),
    };
    let save = SaveMemory::builder(kind, text.join(" "), Origin::User)
        .title(title)
        .project(project)
        .build();
    let embedder = embedding::for_config(&cfg.embed)?;
    let repository = MemoryRepository::at_default_root();
    let outcome = SaveMemoryHandler::new(&repository, embedder.as_ref(), cfg).handle(save)?;
    println!("{}", outcome.describe(kind));
    if matches!(outcome, Outcome::Rejected(_)) {
        std::process::exit(1);
    }
    Ok(())
}

fn list(
    cfg: &Config,
    kind: Option<String>,
    project: Option<std::path::PathBuf>,
    json: bool,
) -> Result<()> {
    let kind = match kind {
        Some(k) => Some(
            MemoryKind::parse(&k)
                .ok_or_else(|| anyhow::anyhow!("--kind must be lesson, fact or episode"))?,
        ),
        None => None,
    };
    let all = if cfg.memory.enabled {
        let reader = MemoryReader::at_default_root();
        ListMemoriesHandler::new(&reader).handle(&Filter { kind, project })?
    } else {
        Vec::new()
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&all)?);
    } else if all.is_empty() {
        println!("no memories yet");
    } else {
        for m in &all {
            let scope = m.facts.project.as_deref().unwrap_or("global");
            println!(
                "{}  {:<7} {}  {}  {}",
                m.id,
                m.facts.kind.as_str(),
                ymd(m.facts.created),
                scope,
                m.text.lines().next().unwrap_or("")
            );
        }
    }
    Ok(())
}

fn forget(cfg: &Config, id: String) -> Result<()> {
    let repository = MemoryRepository::at_default_root();
    let gone = ForgetMemoryHandler::new(&repository, cfg).handle(ForgetMemory { id })?;
    println!(
        "forgot {} {}: {}",
        gone.facts.kind.as_str(),
        gone.id,
        gone.title
    );
    Ok(())
}

fn promote(cfg: &Config, id: String) -> Result<()> {
    let embedder = embedding::for_config(&cfg.embed)?;
    let repository = MemoryRepository::at_default_root();
    let out = PromoteMemoryHandler::new(&repository, embedder.as_ref(), cfg)
        .handle(PromoteMemory { id: id.clone() })?;
    match out {
        Outcome::Rejected(reason) => println!("{reason}"),
        _ => println!("promoted {id}: it now applies in every project"),
    }
    Ok(())
}

fn distill(cfg: &Config, all: bool, session: Option<std::path::PathBuf>) -> Result<()> {
    if let Some(path) = session {
        let agent = session_agent::SessionAgent::sniff(&path);
        let repository = MemoryRepository::at_default_root();
        let out =
            DistillSessionHandler::new(&repository, cfg).handle(DistillSession { agent, path })?;
        println!("{}", out.describe(MemoryKind::Episode));
    } else {
        let limit = if all { usize::MAX } else { 1 };
        let r = distill_pending(
            cfg,
            DistillPending {
                limit,
                require_idle: false,
            },
        )?;
        println!(
            "distilled {} of {} pending session(s){}",
            r.distilled,
            r.candidates,
            r.latched
                .as_deref()
                .map(|l| format!(" — stopped: {l}"))
                .unwrap_or_default()
        );
    }
    Ok(())
}

fn export(cfg: &Config, out: Option<std::path::PathBuf>) -> Result<()> {
    let reader = MemoryReader::at_default_root();
    let rows = ExportMemoriesHandler::new(&reader, cfg.embed.dimensions).handle()?;
    let mut text = String::new();
    for r in &rows {
        text.push_str(&serde_json::to_string(r)?);
        text.push('\n');
    }
    match out {
        Some(p) => {
            std::fs::write(&p, text)?;
            println!("wrote {} memories to {}", rows.len(), p.display());
        }
        None => print!("{text}"),
    }
    Ok(())
}

fn import(cfg: &Config, file: std::path::PathBuf) -> Result<()> {
    let text = std::fs::read_to_string(&file)?;
    let rows: Vec<ExportRow> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    let embedders = shared_bulk_embedder(cfg)?;
    let repository = MemoryRepository::at_default_root();
    let (saved, skipped) =
        ImportMemoriesHandler::new(&repository, &embedders, cfg).handle(ImportMemories { rows })?;
    println!("imported {saved} memories, skipped {skipped} duplicates");
    Ok(())
}

fn rebuild(cfg: &Config) -> Result<()> {
    let embedders = shared_bulk_embedder(cfg)?;
    let repository = MemoryRepository::at_default_root();
    let rebuilt = RebuildMemoriesHandler::new(&repository, &embedders, cfg).handle()?;
    if let Some(kept) = &rebuilt.unreadable_store {
        println!(
            "the memory store could not be read, so its memories were restored from \
             the last published copy; the unreadable store is kept at {}",
            kept.display()
        );
    }
    println!(
        "rebuilt {} memories with {}",
        rebuilt.memories, cfg.embed.model
    );
    Ok(())
}

pub(super) fn distill_pending(cfg: &Config, pending: DistillPending) -> Result<DistillReport> {
    let repository = MemoryRepository::at_default_root();
    let transcripts = transcript::SessionRoots::from_env();
    DistillPendingHandler::new(&repository, cfg, &transcripts, &Config::db_path()).handle(pending)
}
