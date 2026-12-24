use super::DashboardError;
use crate::config::Config;
use crate::contexts::memory::{
    EditMemory, EditMemoryHandler, ForgetMemory, ForgetMemoryHandler, MemoryRepository, Outcome,
    SaveMemory, SaveMemoryHandler,
};

static MEMORY_WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Debug, Clone, serde::Deserialize)]
pub struct SaveRequest {
    pub id: Option<String>,
    pub kind: String,
    pub text: String,
    pub scope: String,
    pub confidence: Option<u8>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct DeleteRequest {
    pub id: String,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "outcome", rename_all = "lowercase")]
pub enum SaveOutcome {
    Saved { id: String },
    Replaced { id: String, previous_title: String },
    Duplicate { id: String },
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DeleteOutcome {
    pub id: String,
    pub title: String,
}

fn memory_busy() -> Option<DashboardError> {
    let db = crate::contexts::memory::store_dir(&crate::contexts::memory::default_root());
    crate::index::IndexLock::is_held(&db)
        .then(|| DashboardError::Conflict(crate::contexts::memory::MemoryBusy.to_string()))
}

fn memory_failure(e: anyhow::Error) -> DashboardError {
    if e.downcast_ref::<crate::contexts::memory::MemoryNotFound>()
        .is_some()
        || e.downcast_ref::<crate::contexts::memory::MemoryAmbiguous>()
            .is_some()
    {
        return DashboardError::NotFound(format!("{e}"));
    }
    if e.downcast_ref::<crate::contexts::memory::MemoryBusy>()
        .is_some()
    {
        return DashboardError::Conflict(format!("{e}"));
    }
    DashboardError::Unavailable(format!("{e:#}"))
}

pub fn save(cfg: &Config, req: SaveRequest) -> Result<SaveOutcome, DashboardError> {
    let _writing = MEMORY_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let _priority = crate::index::QueryPriority::announce(&Config::db_path());
    let Some(kind) = crate::contexts::memory::MemoryKind::parse(&req.kind) else {
        return Err(DashboardError::BadRequest(format!(
            "kind `{}` is not lesson, fact or episode",
            req.kind
        )));
    };
    if let Some(busy) = memory_busy() {
        return Err(busy);
    }
    if req.confidence.is_some_and(|c| c > 100) {
        return Err(DashboardError::BadRequest(
            "confidence is a percent, so it must be 0 to 100".to_string(),
        ));
    }
    let project = match req.scope.trim() {
        "global" | "" => None,
        p => Some(std::path::PathBuf::from(p)),
    };
    let save = SaveMemory::builder(kind, req.text, crate::contexts::memory::Origin::User)
        .project(project)
        .confidence(req.confidence.unwrap_or(100))
        .build();
    let done = match &req.id {
        Some(id) if id.trim().is_empty() => {
            return Err(DashboardError::BadRequest(
                "an edit must name the id it is editing".to_string(),
            ));
        }
        Some(id) => edit_memory(cfg, id, save),
        None => save_memory(cfg, save),
    };
    match done.map_err(memory_failure)? {
        Outcome::Rejected(why) => Err(DashboardError::BadRequest(why)),
        Outcome::Saved { id } => Ok(SaveOutcome::Saved { id }),
        Outcome::Replaced {
            id, previous_title, ..
        } => Ok(SaveOutcome::Replaced { id, previous_title }),
        Outcome::Duplicate { of } => Ok(SaveOutcome::Duplicate { id: of }),
    }
}

fn save_memory(cfg: &Config, save: SaveMemory) -> anyhow::Result<Outcome> {
    let embedder = crate::embed::for_config(&cfg.embed)?;
    let repository = MemoryRepository::at_default_root();
    SaveMemoryHandler::new(&repository, embedder.as_ref(), cfg).handle(save)
}

fn edit_memory(cfg: &Config, id: &str, replacement: SaveMemory) -> anyhow::Result<Outcome> {
    let embedder = crate::embed::for_config(&cfg.embed)?;
    let repository = MemoryRepository::at_default_root();
    let id = id.to_string();
    EditMemoryHandler::new(&repository, embedder.as_ref(), cfg)
        .handle(EditMemory { id, replacement })
}

pub fn delete(cfg: &Config, req: DeleteRequest) -> Result<DeleteOutcome, DashboardError> {
    let _writing = MEMORY_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    if req.id.trim().is_empty() {
        return Err(DashboardError::BadRequest(
            "a delete must name the id it is deleting".to_string(),
        ));
    }
    if let Some(busy) = memory_busy() {
        return Err(busy);
    }
    let forgotten = ForgetMemoryHandler::new(&MemoryRepository::at_default_root(), cfg)
        .handle(ForgetMemory { id: req.id })
        .map_err(memory_failure)?;
    Ok(DeleteOutcome {
        id: forgotten.id,
        title: forgotten.title,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_failure_is_classified_by_its_type_not_by_its_words() {
        use crate::contexts::memory::{MemoryAmbiguous, MemoryBusy, MemoryNotFound};
        let conflict = |e: anyhow::Error| matches!(memory_failure(e), DashboardError::Conflict(_));
        let not_found = |e: anyhow::Error| matches!(memory_failure(e), DashboardError::NotFound(_));
        let unavailable =
            |e: anyhow::Error| matches!(memory_failure(e), DashboardError::Unavailable(_));
        assert!(conflict(MemoryBusy.into()));
        assert!(
            conflict(anyhow::Error::from(MemoryBusy).context("saving a memory")),
            "a busy store is still a conflict once a caller has added context"
        );
        assert!(not_found(MemoryNotFound("abc".into()).into()));
        assert!(not_found(
            MemoryAmbiguous {
                id: "a".into(),
                matches: 2
            }
            .into()
        ));
        assert!(
            unavailable(anyhow::anyhow!("{MemoryBusy}")),
            "an error that only says it is busy is not a busy store"
        );
        assert!(unavailable(anyhow::anyhow!("the id matches 2 memories")));
    }
}
