use super::distill_session::{DistillSession, DistillSessionHandler};
use super::save_memory::session_id;
use crate::contexts::corpus;
use crate::contexts::corpus::loaders::transcript::SessionRoots;
use crate::contexts::memory::domain::confidence::DISABLED;
use crate::contexts::memory::domain::error::SummaryCutOff;
use crate::contexts::memory::domain::memory::{Filter, Memory, Outcome};
use crate::contexts::memory::infrastructure::distill_ledger::{self, Entry, Verdict};
use crate::contexts::memory::infrastructure::memory_repository::MemoryRepository;
use crate::contexts::memory::infrastructure::quiet_sessions::{candidates, distillable, Known};
use crate::contexts::memory::infrastructure::summary_model::is_connection_failure;
use crate::shared::domain::config::Config;
use crate::shared::domain::memory_facts::MemoryKind;
use crate::shared::domain::model::Document;
use crate::shared::domain::session_agent::SessionAgent;
use crate::shared::infrastructure::clock::now_secs;
use anyhow::Result;
use std::collections::{HashMap, HashSet};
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
        if !self.cfg.memory.enabled {
            report.latched = Some(DISABLED.into());
            return Ok(report);
        }
        if pending.require_idle
            && corpus::a_query_was_seen_within(
                self.db,
                std::time::Duration::from_secs(self.cfg.memory.distill_idle_secs),
            )
        {
            report.skipped_idle = true;
            return Ok(report);
        }
        let episodes = self.repository.reader().list(&Filter {
            kind: Some(MemoryKind::Episode),
            project: None,
        })?;
        let judged = self.judged_sessions(&episodes);
        let sessions = candidates(
            &distillable(self.cfg, self.transcripts),
            self.cfg.memory.distill_after_hours,
            &[sessions_of(episodes), judged],
        )?;
        report.candidates = sessions.len();
        let session_handler = DistillSessionHandler::new(self.repository, self.cfg);
        for (path, doc) in sessions.into_iter().take(pending.limit) {
            let agent = SessionAgent::from_uri(&doc.uri).unwrap_or(SessionAgent::ClaudeCode);
            let source_stamp = corpus::stamp(&path);
            let record = |verdict| self.record(&doc, source_stamp.clone(), verdict);
            let decline = |reason: String| {
                eprintln!("rhebok: declined to distill {}: {reason}", path.display());
                record(Verdict::Declined(reason));
            };
            match session_handler.handle(DistillSession {
                agent,
                path: path.clone(),
            }) {
                Ok(Outcome::Saved { .. }) | Ok(Outcome::Replaced { .. }) => {
                    report.distilled += 1;
                    record(Verdict::Distilled);
                }
                Ok(Outcome::Rejected(reason)) => decline(reason),
                Ok(Outcome::Duplicate { of }) => {
                    decline(format!("a near-duplicate of the episode {of}"))
                }
                Err(e) if is_connection_failure(&e) => {
                    report.latched = Some(format!("{e:#}"));
                    eprintln!("rhebok: distillation stopped for this run — {e:#}");
                    break;
                }
                Err(e) if e.is::<SummaryCutOff>() => decline(format!("{e:#}")),
                Err(e) => eprintln!("rhebok: could not distill {}: {e:#}", path.display()),
            }
        }
        Ok(report)
    }

    fn record(&self, doc: &Document, source_stamp: Option<String>, verdict: Verdict) {
        let entry = Entry {
            source_hash: doc.content_hash.clone(),
            source_stamp,
            model: self.cfg.memory.distill_model.clone(),
            verdict,
            at: now_secs(),
        };
        if let Err(e) = distill_ledger::record(self.repository.root(), &doc.uri, entry) {
            eprintln!("rhebok: could not record the result for {}: {e:#}", doc.uri);
        }
    }

    fn judged_sessions(&self, episodes: &[Memory]) -> HashMap<String, Known> {
        let episode_ids: HashSet<&str> = episodes.iter().map(|e| e.id.as_str()).collect();
        let still_counts = |uri: &str, entry: &Entry| match entry.verdict {
            Verdict::Declined(_) => entry.model == self.cfg.memory.distill_model,
            Verdict::Distilled => {
                session_id(uri).is_some_and(|id| episode_ids.contains(id.as_str()))
            }
        };
        distill_ledger::read(self.repository.root())
            .into_iter()
            .filter(|(uri, entry)| still_counts(uri, entry))
            .map(|(uri, entry)| {
                let known = Known {
                    source_hash: entry.source_hash,
                    created: entry.at,
                    source_stamp: entry.source_stamp,
                };
                (uri, known)
            })
            .collect()
    }
}

fn sessions_of(episodes: Vec<Memory>) -> HashMap<String, Known> {
    let known = |episode: Memory| {
        let facts = episode.facts;
        let known = Known {
            source_hash: facts.source_hash?,
            created: facts.created,
            source_stamp: facts.source_stamp,
        };
        Some((facts.session?, known))
    };
    episodes.into_iter().filter_map(known).collect()
}
