use crate::config::Config;
use crate::contexts::memory::domain::memory::{id_from_uri, ExportRow, Filter, Memory, MemoryMeta};
use crate::shared::domain::memory_facts::{MemoryFacts, MemoryKind};
use crate::shared::infrastructure::files::set_aside;
use crate::shared::infrastructure::pack::{records, Pack};
use crate::shared::infrastructure::store::IndexReader;
use anyhow::Result;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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

fn live_or_set_aside(live: PathBuf) -> PathBuf {
    let aside = set_aside(&live);
    if !live.exists() && aside.exists() {
        return aside;
    }
    live
}

fn readable_store(root: &Path) -> PathBuf {
    live_or_set_aside(store_dir(root))
}

fn readable_pack(root: &Path) -> PathBuf {
    live_or_set_aside(pack_dir(root))
}

pub fn default_root() -> PathBuf {
    root(&Config::db_path())
}

pub fn open_pack(cfg: &Config, model_id: &str) -> Result<Option<Pack>> {
    if !cfg.memory.enabled {
        return Ok(None);
    }
    crate::shared::infrastructure::pack::open_pack_beside(
        &readable_pack(&default_root()),
        model_id,
        cfg.embed.dimensions,
    )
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
        readable_store(&self.root).exists()
    }

    pub fn list(&self, f: &Filter) -> Result<Vec<Memory>> {
        let dir = readable_pack(&self.root);
        if !dir.join(records::REC_FILE).exists() {
            return Ok(Vec::new());
        }
        let reader = records::Reader::open(&dir)?;
        let mut sections: BTreeMap<String, Vec<records::Record>> = BTreeMap::new();
        for row in 0..reader.len() {
            let rec = reader.get(row)?;
            if rec.memory.is_some() {
                sections.entry(rec.doc_id.clone()).or_default().push(rec);
            }
        }
        let mut out: Vec<Memory> = Vec::new();
        for m in sections.into_values().map(memory_from_sections) {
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

    pub fn lists_whole_texts(&self) -> bool {
        let dir = readable_pack(&self.root);
        let first = records::Reader::open(&dir).and_then(|reader| reader.get(0));
        first.map_or(true, |rec| {
            rec.memory.is_none() || rec.memory_text.is_some()
        })
    }

    pub fn published_rows(&self) -> Result<Vec<ExportRow>> {
        let all = self.list(&Filter::default())?;
        Ok(all
            .into_iter()
            .map(|m| export_row(m.facts, m.title, m.text))
            .collect())
    }

    pub fn export_rows(&self, dims: usize) -> Result<Vec<ExportRow>> {
        let dir = readable_store(&self.root);
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let store = IndexReader::open(&dir, dims)?;
        let mut out = Vec::new();
        for (_, title, meta) in store.all_documents_meta()? {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&meta) else {
                continue;
            };
            let Ok(m) = serde_json::from_value::<MemoryMeta>(v["memory"].clone()) else {
                continue;
            };
            out.push(export_row(m.facts, title, m.text));
        }
        out.sort_by(|a, b| a.created.cmp(&b.created).then_with(|| a.text.cmp(&b.text)));
        Ok(out)
    }

    pub fn count_documents(&self, dims: usize) -> Result<i64> {
        let dir = readable_store(&self.root);
        if !dir.exists() {
            return Ok(0);
        }
        IndexReader::open(&dir, dims)?.count_documents()
    }

    pub fn find(&self, doc_id: &str) -> Result<Option<Memory>> {
        let all = self.list(&Filter::default())?;
        Ok(all.into_iter().find(|m| m.doc_id == doc_id))
    }

    pub fn has_vectors(&self, model_id: &str, dims: usize) -> Result<bool> {
        let pack = crate::shared::infrastructure::pack::open_pack_beside(
            &readable_pack(&self.root),
            model_id,
            dims,
        )?;
        Ok(pack.is_some_and(|pack| pack.has_vectors()))
    }

    pub fn nearest_of_kind(
        &self,
        query: &[f32],
        model_id: &str,
        kind: MemoryKind,
        min_similarity: f32,
        in_scope: impl Fn(Option<&str>) -> bool,
    ) -> Result<Option<Memory>> {
        let dir = readable_pack(&self.root);
        let Some(pack) =
            crate::shared::infrastructure::pack::open_pack_beside(&dir, model_id, query.len())?
        else {
            return Ok(None);
        };
        if !pack.has_vectors() {
            return Ok(None);
        }
        let every_row = pack.rows();
        let near = pack.search(query, every_row, every_row.max(DEDUPE_EFS))?;
        let nearest = near.into_iter().find(|(rec, similarity)| {
            *similarity >= min_similarity
                && rec
                    .memory
                    .as_ref()
                    .is_some_and(|facts| facts.kind == kind && in_scope(facts.project.as_deref()))
        });
        Ok(nearest.map(|(rec, _)| memory_from_sections(vec![rec])))
    }
}

fn export_row(facts: MemoryFacts, title: String, text: String) -> ExportRow {
    ExportRow {
        kind: facts.kind,
        text,
        title,
        project: facts.project,
        confidence: facts.confidence,
        origin: facts.origin,
        created: facts.created,
        session: facts.session,
        source_hash: facts.source_hash,
        source_stamp: facts.source_stamp,
    }
}

fn memory_from_sections(mut sections: Vec<records::Record>) -> Memory {
    sections.sort_by_key(|rec| (rec.chunk_id.len(), rec.chunk_id.clone()));
    let joined = || {
        let texts: Vec<&str> = sections.iter().map(|rec| rec.text.as_str()).collect();
        texts.join("\n")
    };
    let text = sections[0].memory_text.clone().unwrap_or_else(joined);
    let first = sections.swap_remove(0);
    Memory {
        id: id_from_uri(&first.uri).unwrap_or_default().to_string(),
        uri: first.uri,
        doc_id: first.doc_id,
        title: first.title,
        text,
        facts: first
            .memory
            .expect("memory_from_sections is only called on memory rows"),
    }
}
