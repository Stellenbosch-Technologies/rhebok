use crate::config::Config;
use crate::contexts::memory::domain::memory::{id_from_uri, ExportRow, Filter, Memory, MemoryMeta};
use crate::pack::{records, Pack};
use crate::shared::domain::memory_facts::MemoryKind;
use crate::store::Store;
use anyhow::Result;
use std::path::{Path, PathBuf};

const DEDUPE_K: usize = 5;

const DEDUPE_EFS: usize = 50;

pub fn root(db: &Path) -> PathBuf {
    db.with_file_name("memory")
}

pub fn store_dir(root: &Path) -> PathBuf {
    root.join("db")
}

pub fn pack_dir(root: &Path) -> PathBuf {
    root.join("pack")
}

pub fn default_root() -> PathBuf {
    root(&Config::db_path())
}

pub fn open_pack(cfg: &Config, model_id: &str) -> Result<Option<Pack>> {
    if !cfg.memory.enabled {
        return Ok(None);
    }
    crate::pack::open_pack_beside(&pack_dir(&default_root()), model_id, cfg.embed.dimensions)
}

pub struct MemoryReader {
    root: PathBuf,
}

impl MemoryReader {
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn at_default_root() -> Self {
        Self::at(default_root())
    }

    pub fn has_a_store(&self) -> bool {
        store_dir(&self.root).exists()
    }

    pub fn list(&self, f: &Filter) -> Result<Vec<Memory>> {
        let dir = pack_dir(&self.root);
        if !dir.join(records::REC_FILE).exists() {
            return Ok(Vec::new());
        }
        let reader = records::Reader::open(&dir)?;
        let mut out: Vec<Memory> = Vec::new();
        let mut seen: std::collections::HashSet<String> = Default::default();
        for row in 0..reader.len() {
            let rec = reader.get(row)?;
            if rec.memory.is_none() || !seen.insert(rec.doc_id.clone()) {
                continue;
            }
            let m = memory_from_record(&rec);
            if let Some(k) = f.kind {
                if m.facts.kind != k {
                    continue;
                }
            }
            if let Some(p) = &f.project {
                if m.facts.project.as_deref() != Some(&p.display().to_string()) {
                    continue;
                }
            }
            out.push(m);
        }
        out.sort_by(|a, b| {
            b.facts
                .created
                .cmp(&a.facts.created)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(out)
    }

    pub fn export_rows(&self, dims: usize) -> Result<Vec<ExportRow>> {
        let dir = store_dir(&self.root);
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let store = Store::open_existing(&dir, dims)?;
        let mut out = Vec::new();
        for (_, title, meta) in store.all_documents_meta()? {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&meta) else {
                continue;
            };
            let Ok(m) = serde_json::from_value::<MemoryMeta>(v["memory"].clone()) else {
                continue;
            };
            out.push(ExportRow {
                kind: m.facts.kind,
                text: m.text,
                title,
                project: m.facts.project,
                confidence: m.facts.confidence,
                origin: m.facts.origin,
                created: m.facts.created,
                session: m.facts.session,
                source_hash: m.facts.source_hash,
                source_stamp: m.facts.source_stamp,
            });
        }
        out.sort_by(|a, b| a.created.cmp(&b.created).then_with(|| a.text.cmp(&b.text)));
        Ok(out)
    }

    pub fn count_documents(&self, dims: usize) -> Result<i64> {
        let dir = store_dir(&self.root);
        if !dir.exists() {
            return Ok(0);
        }
        Store::open_existing(&dir, dims)?.count_documents()
    }

    pub fn find(&self, doc_id: &str) -> Result<Option<Memory>> {
        let all = self.list(&Filter::default())?;
        Ok(all.into_iter().find(|m| m.doc_id == doc_id))
    }

    pub fn has_vectors(&self, model_id: &str, dims: usize) -> Result<bool> {
        let pack = crate::pack::open_pack_beside(&pack_dir(&self.root), model_id, dims)?;
        Ok(pack.is_some_and(|pack| pack.has_vectors()))
    }

    pub fn nearest_of_kind(
        &self,
        query: &[f32],
        model_id: &str,
        kind: MemoryKind,
        min_similarity: f32,
    ) -> Result<Option<Memory>> {
        let dir = pack_dir(&self.root);
        let Some(pack) = crate::pack::open_pack_beside(&dir, model_id, query.len())? else {
            return Ok(None);
        };
        if !pack.has_vectors() {
            return Ok(None);
        }
        for (rec, sim) in pack.search(query, DEDUPE_K, DEDUPE_EFS)? {
            let Some(facts) = &rec.memory else { continue };
            if facts.kind != kind || sim < min_similarity {
                continue;
            }
            return Ok(Some(memory_from_record(&rec)));
        }
        Ok(None)
    }
}

fn memory_from_record(rec: &records::Record) -> Memory {
    Memory {
        id: id_from_uri(&rec.uri).unwrap_or_default().to_string(),
        uri: rec.uri.clone(),
        doc_id: rec.doc_id.clone(),
        title: rec.title.clone(),
        text: rec.text.clone(),
        facts: rec
            .memory
            .clone()
            .expect("memory_from_record is only called on memory rows"),
    }
}
