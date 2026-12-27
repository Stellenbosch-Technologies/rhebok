use crate::contexts::corpus::loaders::codex;
use crate::contexts::embedding::Embedder;
use crate::contexts::memory::domain::confidence::accepted_text;
use crate::contexts::memory::domain::duplicate::{judge, over_cap, Verdict};
use crate::contexts::memory::domain::memory::{
    document_of, memory_id, summary_title, uri_for, Filter, Outcome,
};
use crate::contexts::memory::infrastructure::embedded_memory::EmbeddedMemory;
use crate::contexts::memory::infrastructure::memory_reader::MemoryReader;
use crate::contexts::memory::infrastructure::memory_repository::{
    Change, Decision, MemoryRepository,
};
use crate::contexts::projects;
use crate::shared::domain::config::Config;
use crate::shared::domain::memory_facts::{MemoryFacts, MemoryKind, Origin};
use crate::shared::domain::model::Document;
use crate::shared::infrastructure::clock::now_secs;
use anyhow::Result;
use std::path::{Path, PathBuf};

const SURE: u8 = 100;

#[derive(Debug, Clone)]
pub struct SaveMemory {
    pub kind: MemoryKind,
    pub text: String,
    pub title: Option<String>,
    pub project: Option<PathBuf>,
    pub confidence: u8,
    pub origin: Origin,
    pub session: Option<String>,
    pub source_hash: Option<String>,
    pub source_stamp: Option<String>,
    pub created: Option<i64>,
}

impl SaveMemory {
    pub fn builder(kind: MemoryKind, text: impl Into<String>, origin: Origin) -> SaveMemoryBuilder {
        SaveMemoryBuilder(SaveMemory {
            kind,
            text: text.into(),
            title: None,
            project: None,
            confidence: SURE,
            origin,
            session: None,
            source_hash: None,
            source_stamp: None,
            created: None,
        })
    }
}

#[must_use]
pub struct SaveMemoryBuilder(SaveMemory);

impl SaveMemoryBuilder {
    pub fn confidence(mut self, percent: u8) -> Self {
        self.0.confidence = percent;
        self
    }

    pub fn title(mut self, title: impl Into<Option<String>>) -> Self {
        self.0.title = title.into();
        self
    }

    pub fn project(mut self, project: impl Into<Option<PathBuf>>) -> Self {
        self.0.project = project.into();
        self
    }

    pub fn session(mut self, uri: impl Into<Option<String>>) -> Self {
        self.0.session = uri.into();
        self
    }

    pub fn source_hash(mut self, hash: impl Into<Option<String>>) -> Self {
        self.0.source_hash = hash.into();
        self
    }

    pub fn source_stamp(mut self, stamp: impl Into<Option<String>>) -> Self {
        self.0.source_stamp = stamp.into();
        self
    }

    pub fn created(mut self, secs: impl Into<Option<i64>>) -> Self {
        self.0.created = secs.into();
        self
    }

    pub fn build(self) -> SaveMemory {
        self.0
    }
}

type Embeddings = (Vec<f32>, EmbeddedMemory);

pub struct SaveMemoryHandler<'a> {
    repository: &'a MemoryRepository,
    embedder: &'a dyn Embedder,
    cfg: &'a Config,
}

impl<'a> SaveMemoryHandler<'a> {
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

    pub fn handle(&self, r: SaveMemory) -> Result<Outcome> {
        let text = match accepted_text(self.cfg, &r.text, r.origin, r.confidence) {
            Ok(text) => text,
            Err(reason) => return Ok(Outcome::Rejected(reason)),
        };
        let (id, document) = document_for(&r, &text);
        let doc_id = document.id.clone();

        let existing = self.repository.reader().list(&Filter::default())?;
        if let Verdict::DuplicateOf(of) = judge(&existing, None, r.kind, &doc_id, &text) {
            return Ok(Outcome::Duplicate { of });
        }

        let model_id = self.embedder.model_id();
        let dims = self.embedder.dimensions();
        let (query, embedded) = if self.repository.reader().has_vectors(&model_id, dims)? {
            self.fail_fast_then_embed(&text, document)?
        } else {
            self.load_the_model_then_embed(&text, document)?
        };
        let similarity = self.cfg.memory.duplicate_similarity;
        let project = r.project.as_ref().map(|p| p.display().to_string());
        let nearest_in = |reader: &MemoryReader| {
            reader.nearest_of_kind(&query, &model_id, r.kind, similarity, |other| {
                self.is_the_same_scope(project.as_deref(), other)
            })
        };
        let nearest = nearest_in(&self.repository.reader())?;
        if let Verdict::DuplicateOf(of) = judge(&existing, nearest, r.kind, &doc_id, &text) {
            return Ok(Outcome::Duplicate { of });
        }

        self.repository.write(dims, |reader| {
            let existing = reader.list(&Filter::default())?;
            let nearest = nearest_in(reader)?;
            let previous = match judge(&existing, nearest, r.kind, &doc_id, &text) {
                Verdict::DuplicateOf(of) => return Ok(Decision::Leave(Outcome::Duplicate { of })),
                Verdict::Replaces(previous) => Some(previous),
                Verdict::New => None,
            };
            let replaced = previous.as_ref().map(|m| m.doc_id.as_str());
            let max = self.cfg.memory.max_memories;
            let dropped = over_cap(&existing, &[&doc_id], replaced, max);
            let deleted = previous.iter().map(|m| m.doc_id.clone()).chain(dropped);
            let mut changes = vec![Change::Put(Box::new(embedded))];
            changes.extend(deleted.map(|doc_id| Change::Delete { doc_id }));
            let outcome = match previous {
                Some(previous) => Outcome::Replaced {
                    id,
                    previous: previous.id,
                    previous_title: previous.title,
                },
                None => Outcome::Saved { id },
            };
            Ok(Decision::Apply { changes, outcome })
        })
    }

    fn is_the_same_scope(&self, one: Option<&str>, other: Option<&str>) -> bool {
        match (one, other) {
            (Some(one), Some(other)) => {
                one == other || self.project_named_by(one) == self.project_named_by(other)
            }
            (one, other) => one == other,
        }
    }

    fn project_named_by(&self, saved: &str) -> String {
        let folder = Path::new(saved);
        if !folder.is_absolute() {
            return saved.to_string();
        }
        let resolution = projects::resolve(self.cfg, folder);
        resolution.name().unwrap_or(saved).to_string()
    }

    fn fail_fast_then_embed(&self, text: &str, document: Document) -> Result<Embeddings> {
        let query = self.embedder.embed_query(text)?;
        Ok((query, EmbeddedMemory::embed(document, self.embedder)?))
    }

    fn load_the_model_then_embed(&self, text: &str, document: Document) -> Result<Embeddings> {
        let embedded = EmbeddedMemory::embed(document, self.embedder)?;
        Ok((self.embedder.embed_query(text)?, embedded))
    }
}

pub fn document_for(r: &SaveMemory, text: &str) -> (String, Document) {
    let id = match r.kind {
        MemoryKind::Episode => r.session.as_deref().and_then(session_id),
        _ => None,
    }
    .unwrap_or_else(|| memory_id(r.kind, text));
    let title = r.title.clone().unwrap_or_else(|| summary_title(text));
    let facts = MemoryFacts {
        kind: r.kind,
        created: r.created.unwrap_or_else(now_secs),
        project: r.project.as_ref().map(|p| p.display().to_string()),
        origin: r.origin,
        confidence: r.confidence,
        session: r.session.clone(),
        source_hash: r.source_hash.clone(),
        source_stamp: r.source_stamp.clone(),
    };
    let document = document_of(&uri_for(r.kind, &id), &title, text, facts);
    (id, document)
}

pub fn session_id(session_uri: &str) -> Option<String> {
    use crate::shared::domain::session_agent::SessionAgent;
    let stem = SessionAgent::path_of(session_uri)
        .unwrap_or(Path::new(session_uri))
        .file_stem()?
        .to_str()?;
    Some(match SessionAgent::from_uri(session_uri) {
        Some(SessionAgent::Codex) => codex::id_from_file_stem(stem),
        _ => stem.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_builder_takes_its_origin_and_defaults_to_a_sure_global_memory() {
        let m =
            SaveMemory::builder(MemoryKind::Lesson, "Never comment code.", Origin::Claude).build();
        assert_eq!((m.origin, m.confidence), (Origin::Claude, 100));
        assert!(m.title.is_none() && m.project.is_none() && m.session.is_none());
        assert!(m.source_hash.is_none() && m.source_stamp.is_none() && m.created.is_none());
    }

    #[test]
    fn a_builder_carries_every_optional_part() {
        let m = SaveMemory::builder(MemoryKind::Episode, "Moved memory.", Origin::Distill)
            .confidence(70)
            .title("a title".to_string())
            .project(PathBuf::from("/a/project"))
            .session("claude-session:///a.jsonl".to_string())
            .source_hash("a hash".to_string())
            .source_stamp("a stamp".to_string())
            .created(1_700_000_000)
            .build();
        assert_eq!(
            (m.kind, m.text.as_str()),
            (MemoryKind::Episode, "Moved memory.")
        );
        assert_eq!((m.origin, m.confidence), (Origin::Distill, 70));
        assert_eq!(m.title.as_deref(), Some("a title"));
        assert_eq!(m.project, Some(PathBuf::from("/a/project")));
        assert_eq!(m.session.as_deref(), Some("claude-session:///a.jsonl"));
        assert_eq!(m.source_hash.as_deref(), Some("a hash"));
        assert_eq!(m.source_stamp.as_deref(), Some("a stamp"));
        assert_eq!(m.created, Some(1_700_000_000));
    }
}
