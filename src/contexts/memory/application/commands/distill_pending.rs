use super::distill_session::{DistillSession, DistillSessionHandler};
use crate::contexts::corpus;
use crate::contexts::corpus::loaders::transcript::SessionRoots;
use crate::contexts::memory::domain::memory::{Filter, Outcome};
use crate::contexts::memory::infrastructure::memory_repository::MemoryRepository;
use crate::contexts::memory::infrastructure::quiet_sessions::{candidates, distillable, Known};
use crate::contexts::memory::infrastructure::summary_model::is_connection_failure;
use crate::shared::domain::config::Config;
use crate::shared::domain::memory_facts::MemoryKind;
use crate::shared::domain::session_agent::SessionAgent;
use anyhow::Result;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DistillReport {
    pub candidates: usize,
    pub distilled: usize,
    pub skipped_idle: bool,
    pub latched: Option<String>,
}

pub fn runs_automatically(cfg: &Config) -> bool {
    cfg.index_transcripts && cfg.memory.enabled && cfg.memory.distill_episodes
}

pub struct DistillPending {
    pub limit: usize,
    pub require_idle: bool,
}

pub struct DistillPendingHandler<'a> {
    repository: &'a MemoryRepository,
    cfg: &'a Config,
    transcripts: &'a SessionRoots,
    db: &'a Path,
}

impl<'a> DistillPendingHandler<'a> {
    pub fn new(
        repository: &'a MemoryRepository,
        cfg: &'a Config,
        transcripts: &'a SessionRoots,
        db: &'a Path,
    ) -> Self {
        Self {
            repository,
            cfg,
            transcripts,
            db,
        }
    }

    pub fn handle(&self, pending: DistillPending) -> Result<DistillReport> {
        let mut report = DistillReport::default();
        if pending.require_idle
            && corpus::a_query_was_seen_within(
                self.db,
                std::time::Duration::from_secs(self.cfg.memory.distill_idle_secs),
            )
        {
            report.skipped_idle = true;
            return Ok(report);
        }
        let known = self.known_sessions()?;
        let sessions = candidates(
            &distillable(self.cfg, self.transcripts),
            self.cfg.memory.distill_after_hours,
            &known,
        )?;
        report.candidates = sessions.len();
        let session_handler = DistillSessionHandler::new(self.repository, self.cfg);
        for (path, doc) in sessions.into_iter().take(pending.limit) {
            let agent = SessionAgent::from_uri(&doc.uri).unwrap_or(SessionAgent::ClaudeCode);
            match session_handler.handle(DistillSession {
                agent,
                path: path.clone(),
            }) {
                Ok(Outcome::Saved { .. }) | Ok(Outcome::Replaced { .. }) => report.distilled += 1,
                Ok(_) => {}
                Err(e) if is_connection_failure(&e) => {
                    report.latched = Some(format!("{e:#}"));
                    eprintln!("rhebok: distillation stopped for this run — {e:#}");
                    break;
                }
                Err(e) => eprintln!("rhebok: could not distill {}: {e:#}", path.display()),
            }
        }
        Ok(report)
    }

    fn known_sessions(&self) -> Result<HashMap<String, Known>> {
        let mut out = HashMap::new();
        for m in self.repository.reader().list(&Filter {
            kind: Some(MemoryKind::Episode),
            project: None,
        })? {
            let source_stamp = m.facts.source_stamp.clone();
            if let (Some(s), Some(h)) = (m.facts.session, m.facts.source_hash) {
                out.insert(
                    s,
                    Known {
                        source_hash: h,
                        created: m.facts.created,
                        source_stamp,
                    },
                );
            }
        }
        Ok(out)
    }
}
