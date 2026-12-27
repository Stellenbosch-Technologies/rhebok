use super::save_memory::{document_for, SaveMemory};
use crate::contexts::embedding::{bulk, Embedder};
use crate::contexts::memory::domain::confidence::accepted_text;
use crate::contexts::memory::domain::duplicate::over_cap;
use crate::contexts::memory::domain::memory::{ExportRow, Filter};
use crate::contexts::memory::infrastructure::memory_repository::{Batch, MemoryRepository};
use crate::shared::domain::config::Config;
use crate::shared::domain::model::Document;
use anyhow::Result;
use std::path::PathBuf;

pub type Embedders<'a> = &'a dyn Fn() -> Result<Box<dyn Embedder>>;

pub fn shared_bulk_embedder(cfg: &Config) -> Result<impl Fn() -> Result<Box<dyn Embedder>>> {
    let shared: std::sync::Arc<dyn Embedder> = std::sync::Arc::from(bulk::for_bulk(cfg)?.embedder);
    Ok(move || Ok(Box::new(shared.clone()) as Box<dyn Embedder>))
}

pub struct ImportMemories {
    pub rows: Vec<ExportRow>,
}

pub struct ImportMemoriesHandler<'a> {
    repository: &'a MemoryRepository,
    embedders: Embedders<'a>,
    cfg: &'a Config,
}

impl<'a> ImportMemoriesHandler<'a> {
    pub fn new(
        repository: &'a MemoryRepository,
        embedders: Embedders<'a>,
        cfg: &'a Config,
    ) -> Self {
        Self {
            repository,
            embedders,
            cfg,
        }
    }

    pub fn handle(&self, import: ImportMemories) -> Result<(usize, usize)> {
        let memories: Vec<SaveMemory> = import.rows.into_iter().map(imported).collect();
        self.save_all(&memories)
    }

    fn save_all(&self, rows: &[SaveMemory]) -> Result<(usize, usize)> {
        if rows.is_empty() {
            return Ok((0, 0));
        }
        self.repository
            .write_batch((self.embedders)()?, self.cfg, |reader| {
                let existing = reader.list(&Filter::default())?;
                let mut seen: std::collections::HashSet<(String, String)> = existing
                    .iter()
                    .map(|m| (m.doc_id.clone(), m.text.clone()))
                    .collect();

                let mut docs: Vec<Document> = Vec::new();
                let mut saved = 0usize;
                let mut skipped = 0usize;

                for r in rows {
                    let text = match accepted_text(self.cfg, &r.text, r.origin, r.confidence) {
                        Ok(text) => text,
                        Err(_) => {
                            skipped += 1;
                            continue;
                        }
                    };
                    let (_, doc) = document_for(r, &text);
                    if !seen.insert((doc.id.clone(), text)) {
                        skipped += 1;
                        continue;
                    }
                    docs.push(doc);
                    saved += 1;
                }

                let arriving: Vec<&str> = docs.iter().map(|doc| doc.id.as_str()).collect();
                let deleted = over_cap(&existing, &arriving, None, self.cfg.memory.max_memories);
                let batch = Batch {
                    documents: docs,
                    deleted,
                };
                Ok((batch, (saved, skipped)))
            })
    }
}

fn imported(row: ExportRow) -> SaveMemory {
    let ExportRow {
        kind,
        text,
        title,
        project,
        confidence,
        origin,
        created,
        session,
        source_hash,
        source_stamp,
    } = row;
    SaveMemory::builder(kind, text, origin)
        .title(title)
        .project(project.map(PathBuf::from))
        .confidence(confidence)
        .session(session)
        .source_hash(source_hash)
        .source_stamp(source_stamp)
        .created(created)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contexts::memory::infrastructure::memory_reader::MemoryReader;
    use crate::contexts::memory::infrastructure::store_draft::PACK_PUBLISHES;
    use crate::contexts::memory::infrastructure::test_support::{
        CountingEmbedder, PUBLISH_TEST_LOCK,
    };
    use crate::shared::domain::memory_facts::{MemoryKind, Origin};

    fn handler<'a>(repository: &'a MemoryRepository, cfg: &'a Config) -> ImportMemoriesHandler<'a> {
        ImportMemoriesHandler::new(repository, &|| Ok(Box::new(CountingEmbedder)), cfg)
    }

    fn cfg4() -> Config {
        let mut c = Config::default();
        c.embed.dimensions = 4;
        c
    }

    fn row(i: i64) -> ExportRow {
        ExportRow {
            kind: MemoryKind::Fact,
            text: format!("Fact number {i} is distinct enough to embed on its own."),
            title: format!("Fact {i}"),
            project: None,
            confidence: 100,
            origin: Origin::User,
            created: 1_700_000_000 + i,
            session: None,
            source_hash: None,
            source_stamp: Some(format!("stamp-{i}")),
        }
    }

    #[test]
    fn importing_many_rows_publishes_the_pack_exactly_once() {
        let _guard = PUBLISH_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("memory");
        let rows: Vec<ExportRow> = (0..12).map(row).collect();

        let before = PACK_PUBLISHES.load(std::sync::atomic::Ordering::SeqCst);
        let (saved, skipped) = handler(&MemoryRepository::at(&root), &cfg4())
            .handle(ImportMemories { rows })
            .unwrap();
        let after = PACK_PUBLISHES.load(std::sync::atomic::Ordering::SeqCst);

        assert_eq!((saved, skipped), (12, 0));
        assert_eq!(
            after - before,
            1,
            "importing 12 rows must publish the pack exactly once"
        );

        let listed = MemoryReader::at(&root).list(&Filter::default()).unwrap();
        assert_eq!(listed.len(), 12);
        for i in 0..12 {
            let text = format!("Fact number {i} is distinct enough to embed on its own.");
            let m = listed.iter().find(|m| m.text == text).unwrap();
            assert_eq!(m.facts.kind, MemoryKind::Fact);
            assert_eq!(m.facts.created, 1_700_000_000 + i);
            assert_eq!(
                m.facts.source_stamp.as_deref(),
                Some(format!("stamp-{i}").as_str())
            );
        }
    }

    #[test]
    fn an_exact_duplicate_within_one_batch_is_written_once() {
        let _guard = PUBLISH_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("memory");
        let repeated = SaveMemory {
            kind: MemoryKind::Fact,
            text: "The vault lives at ~/notes/vault and nowhere else.".into(),
            title: None,
            project: None,
            confidence: 100,
            origin: Origin::User,
            session: None,
            source_hash: None,
            source_stamp: None,
            created: Some(1_700_000_000),
        };
        let rows = vec![repeated.clone(), repeated];

        let (saved, skipped) = handler(&MemoryRepository::at(&root), &cfg4())
            .save_all(&rows)
            .unwrap();
        assert_eq!((saved, skipped), (1, 1));

        let listed = MemoryReader::at(&root).list(&Filter::default()).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(
            listed[0].text,
            "The vault lives at ~/notes/vault and nowhere else."
        );
    }
}
