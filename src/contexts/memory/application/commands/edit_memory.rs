use super::save_memory::{session_id, SaveMemory};
use crate::contexts::embedding::Embedder;
use crate::contexts::memory::domain::confidence::accepted_text;
use crate::contexts::memory::domain::error::{MemoryBusy, MemoryNotFound};
use crate::contexts::memory::domain::memory::{
    carried_title, document_of, memory_id, resolve_among, uri_for, Filter, Memory, Outcome,
};
use crate::contexts::memory::infrastructure::embedded_memory::{EmbeddedMemory, MissingVector};
use crate::contexts::memory::infrastructure::memory_repository::{
    Change, Decision, MemoryRepository,
};
use crate::shared::domain::config::Config;
use crate::shared::domain::memory_facts::{MemoryFacts, MemoryKind};
use crate::shared::domain::model::Document;
use anyhow::Result;

pub struct EditMemory {
    pub id: String,
    pub replacement: SaveMemory,
}

pub struct EditMemoryHandler<'a> {
    repository: &'a MemoryRepository,
    embedder: &'a dyn Embedder,
    cfg: &'a Config,
}

impl<'a> EditMemoryHandler<'a> {
    pub fn new(
        repository: &'a MemoryRepository,
        embedder: &'a dyn Embedder,
        cfg: &'a Config,
    ) -> Self {
        Self {
            repository,
            embedder,
            cfg,
        }
    }

    pub fn handle(&self, edit: EditMemory) -> Result<Outcome> {
        Rewrite {
            repository: self.repository,
            embedder: self.embedder,
            cfg: self.cfg,
            old_id: &edit.id,
            replacement_for: |_: &Memory| Ok(edit.replacement.clone()),
        }
        .run()
    }
}

#[derive(PartialEq, Eq)]
enum Vectors {
    StoredWhenUnchanged,
    Fresh,
}

enum Plan {
    Stop(Outcome),
    Write { id: String, document: Document },
}

pub struct Rewrite<'a, F> {
    pub repository: &'a MemoryRepository,
    pub embedder: &'a dyn Embedder,
    pub cfg: &'a Config,
    pub old_id: &'a str,
    pub replacement_for: F,
}

impl<F: Fn(&Memory) -> Result<SaveMemory, String>> Rewrite<'_, F> {
    pub fn run(&self) -> Result<Outcome> {
        match self.attempt(Vectors::StoredWhenUnchanged) {
            Err(e) if e.is::<MissingVector>() => self.attempt(Vectors::Fresh).map_err(|e| {
                if e.is::<MissingVector>() {
                    MemoryBusy.into()
                } else {
                    e
                }
            }),
            done => done,
        }
    }

    fn attempt(&self, vectors: Vectors) -> Result<Outcome> {
        let (all, before) = self
            .repository
            .read_again_under_the_lock_if_it_fails(|reader| {
                let all = reader.list(&Filter::default())?;
                let before = resolve_among(&all, self.old_id)?;
                Ok((all, before))
            })?;
        let document = match self.plan(&all, &before) {
            Plan::Stop(outcome) => return Ok(outcome),
            Plan::Write { document, .. } => document,
        };
        let unchanged = document.id == before.doc_id
            && document.title == before.title
            && document.text == before.text;
        let embedded = if unchanged && vectors == Vectors::StoredWhenUnchanged {
            EmbeddedMemory::reusing_stored_vectors(document)
        } else {
            EmbeddedMemory::embed(document, self.embedder)?
        };

        self.repository.write(self.embedder.dimensions(), |reader| {
            let all = reader.list(&Filter::default())?;
            let target = all
                .iter()
                .find(|m| m.doc_id == before.doc_id)
                .ok_or_else(|| MemoryNotFound(self.old_id.trim().to_string()))?;
            let (id, document) = match self.plan(&all, target) {
                Plan::Stop(outcome) => return Ok(Decision::Leave(outcome)),
                Plan::Write { id, document } => (id, document),
            };
            let moved = document.id != target.doc_id;
            let mut changes = vec![Change::Put(Box::new(embedded.with_document(document)))];
            if moved {
                changes.push(Change::Delete {
                    doc_id: target.doc_id.clone(),
                });
            }
            Ok(Decision::Apply {
                changes,
                outcome: Outcome::Replaced {
                    id,
                    previous: target.id.clone(),
                    previous_title: target.title.clone(),
                },
            })
        })
    }

    fn plan(&self, all: &[Memory], target: &Memory) -> Plan {
        let r = match (self.replacement_for)(target) {
            Ok(r) => r,
            Err(reason) => return Plan::Stop(Outcome::Rejected(reason)),
        };
        let text = match accepted_text(self.cfg, &r.text, r.origin, r.confidence) {
            Ok(text) => text,
            Err(reason) => return Plan::Stop(Outcome::Rejected(reason)),
        };
        let (id, document) = rewritten(target, r, &text);
        let collision = all
            .iter()
            .find(|m| m.doc_id == document.id && m.doc_id != target.doc_id);
        match collision {
            Some(other) => Plan::Stop(Outcome::Duplicate {
                of: other.id.clone(),
            }),
            None => Plan::Write { id, document },
        }
    }
}

fn rewritten(target: &Memory, r: SaveMemory, text: &str) -> (String, Document) {
    let session = r.session.or_else(|| target.facts.session.clone());
    let id = match r.kind {
        MemoryKind::Episode => session.as_deref().and_then(session_id),
        _ => None,
    }
    .unwrap_or_else(|| memory_id(r.kind, text));
    let title = r.title.unwrap_or_else(|| carried_title(target, text));
    let facts = MemoryFacts {
        kind: r.kind,
        created: r.created.unwrap_or(target.facts.created),
        project: r.project.map(|p| p.display().to_string()),
        origin: r.origin,
        confidence: r.confidence,
        session,
        source_hash: r.source_hash.or_else(|| target.facts.source_hash.clone()),
        source_stamp: r.source_stamp.or_else(|| target.facts.source_stamp.clone()),
    };
    let document = document_of(&uri_for(r.kind, &id), &title, text, facts);
    (id, document)
}
