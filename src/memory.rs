use crate::contexts::embedding::{self, Embedder};
pub use crate::contexts::memory::*;
use crate::contexts::projects;
use crate::shared::domain::config::{Config, MemoryConfig};
pub use crate::shared::infrastructure::clock::now_secs;
use anyhow::Result;
use std::path::Path;

pub type Remember = SaveMemory;

pub fn remember(cfg: &Config, r: Remember) -> Result<Outcome> {
    let embedder = embedding::for_config(&cfg.embed)?;
    remember_at(&default_root(), cfg, embedder, r)
}

pub fn remember_at(
    root: &Path,
    cfg: &Config,
    embedder: Box<dyn Embedder>,
    r: Remember,
) -> Result<Outcome> {
    SaveMemoryHandler::new(&MemoryRepository::at(root), embedder.as_ref(), cfg).handle(r)
}

pub fn edit(cfg: &Config, id: &str, r: Remember) -> Result<Outcome> {
    let embedder = embedding::for_config(&cfg.embed)?;
    edit_at(&default_root(), cfg, embedder, id, r)
}

pub fn edit_at(
    root: &Path,
    cfg: &Config,
    embedder: Box<dyn Embedder>,
    id: &str,
    replacement: Remember,
) -> Result<Outcome> {
    let id = id.to_string();
    EditMemoryHandler::new(&MemoryRepository::at(root), embedder.as_ref(), cfg)
        .handle(EditMemory { id, replacement })
}

pub fn promote_at(
    root: &Path,
    cfg: &Config,
    embedder: Box<dyn Embedder>,
    id: &str,
) -> Result<Outcome> {
    let id = id.to_string();
    PromoteMemoryHandler::new(&MemoryRepository::at(root), embedder.as_ref(), cfg)
        .handle(PromoteMemory { id })
}

pub fn forget_at(root: &Path, cfg: &Config, id: &str) -> Result<Memory> {
    let id = id.to_string();
    ForgetMemoryHandler::new(&MemoryRepository::at(root), cfg).handle(ForgetMemory { id })
}

pub fn list_at(root: &Path, filter: &Filter) -> Result<Vec<Memory>> {
    ListMemoriesHandler::new(&MemoryReader::at(root)).handle(filter)
}

pub fn export_at(root: &Path, dims: usize) -> Result<Vec<ExportRow>> {
    ExportMemoriesHandler::new(&MemoryReader::at(root), dims).handle()
}

pub fn import_at(
    root: &Path,
    cfg: &Config,
    embedders: Embedders,
    rows: &[ExportRow],
) -> Result<(usize, usize)> {
    let rows = rows.to_vec();
    ImportMemoriesHandler::new(&MemoryRepository::at(root), embedders, cfg)
        .handle(ImportMemories { rows })
}

pub fn rebuild_at(root: &Path, cfg: &Config, embedders: Embedders) -> Result<usize> {
    let rebuilt = RebuildMemoriesHandler::new(&MemoryRepository::at(root), embedders, cfg).handle();
    rebuilt.map(|rebuilt| rebuilt.memories)
}

pub fn republish_an_outdated_pack_at(root: &Path, dims: usize) -> Result<bool> {
    RepublishMemoryPackHandler::new(&MemoryRepository::at(root), dims).handle()
}

pub fn lessons_block_at(
    root: &Path,
    cfg: &MemoryConfig,
    cwd: Option<&Path>,
) -> Result<Option<String>> {
    let filter = projects::MemoryFilter {
        cwd: cwd.map(Path::to_path_buf),
        project: None,
    };
    ShowLessonsHandler::new(&MemoryReader::at(root), cfg).handle(&filter)
}

pub mod distill {
    use crate::contexts::corpus::loaders::transcript::SessionRoots;
    pub use crate::contexts::memory::{
        build_prompt, candidates, distill_input, runs_automatically, DistillModelMissing,
        DistillReport, Known,
    };
    use crate::contexts::memory::{
        DistillPending, DistillPendingHandler, DistillSession, DistillSessionHandler,
        MemoryRepository, Outcome,
    };
    use crate::shared::domain::config::Config;
    use crate::shared::domain::session_agent::SessionAgent;
    use anyhow::Result;
    use std::path::Path;

    pub fn distill_session_at(root: &Path, cfg: &Config, path: &Path) -> Result<Outcome> {
        let agent = SessionAgent::sniff(path);
        let path = path.to_path_buf();
        DistillSessionHandler::new(&MemoryRepository::at(root), cfg)
            .handle(DistillSession { agent, path })
    }

    pub fn distill_pending_at(
        root: &Path,
        cfg: &Config,
        transcripts: &SessionRoots,
        limit: usize,
        require_idle: bool,
    ) -> Result<DistillReport> {
        let db = root.join("unused-db");
        distill_pending_with(root, cfg, transcripts, &db, limit, require_idle)
    }

    pub fn distill_pending_with(
        root: &Path,
        cfg: &Config,
        transcripts: &SessionRoots,
        db: &Path,
        limit: usize,
        require_idle: bool,
    ) -> Result<DistillReport> {
        let pending = DistillPending {
            limit,
            require_idle,
        };
        DistillPendingHandler::new(&MemoryRepository::at(root), cfg, transcripts, db)
            .handle(pending)
    }
}
