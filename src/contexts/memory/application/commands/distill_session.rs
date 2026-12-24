use super::save_memory::{SaveMemory, SaveMemoryHandler};
use crate::config::Config;
use crate::contexts::memory::domain::memory::Outcome;
use crate::contexts::memory::domain::session_digest::{build_prompt, clip_summary, distill_input};
use crate::contexts::memory::infrastructure::memory_repository::MemoryRepository;
use crate::contexts::memory::infrastructure::summary_model::SummaryModel;
use crate::shared::domain::memory_facts::{MemoryKind, Origin};
use crate::shared::domain::session_agent::SessionAgent;
use anyhow::Result;
use std::path::PathBuf;

const EPISODE_CONFIDENCE: u8 = 70;

pub struct DistillSession {
    pub agent: SessionAgent,
    pub path: PathBuf,
}

pub struct DistillSessionHandler<'a> {
    repository: &'a MemoryRepository,
    cfg: &'a Config,
}

impl<'a> DistillSessionHandler<'a> {
    pub fn new(repository: &'a MemoryRepository, cfg: &'a Config) -> Self {
        Self { repository, cfg }
    }

    pub fn handle(&self, distill: DistillSession) -> Result<Outcome> {
        let (doc, turns) = distill.agent.load_session_with_turns(&distill.path)?;
        let source_stamp = crate::index::stamp(&distill.path);
        let input = distill_input(&turns);
        if input.is_empty() {
            return Ok(Outcome::Rejected(
                "nobody wrote anything in this session".into(),
            ));
        }
        let reply = SummaryModel::new(self.cfg).reply(&build_prompt(&input))?;
        let summary = clip_summary(&reply);
        if summary.is_empty() || summary.eq_ignore_ascii_case("nothing") {
            return Ok(Outcome::Rejected(
                "the model judged the session trivial".into(),
            ));
        }
        let project = doc.meta["project"]
            .as_str()
            .filter(|p| !p.is_empty())
            .map(PathBuf::from);
        let started = doc.meta["started"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(10)
            .collect::<String>();
        let name = project
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("session");
        let title = if started.is_empty() {
            format!("{name} session")
        } else {
            format!("{name} session, {started}")
        };
        let embedder = crate::embed::for_config(&self.cfg.embed)?;
        let episode = SaveMemory::builder(MemoryKind::Episode, summary, Origin::Distill)
            .title(title)
            .project(project)
            .confidence(EPISODE_CONFIDENCE)
            .session(doc.uri.clone())
            .source_hash(doc.content_hash.clone())
            .source_stamp(source_stamp)
            .build();
        SaveMemoryHandler::new(self.repository, embedder.as_ref(), self.cfg).handle(episode)
    }
}
