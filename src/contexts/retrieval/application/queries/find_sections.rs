use crate::contexts::memory;
use crate::shared::domain::config::Config;
use crate::shared::domain::model::Document;
use crate::shared::infrastructure::pack::records::Record;
use crate::shared::infrastructure::pack::{self, Pack};
use anyhow::Result;
use std::path::Path;

pub struct ReadablePacks {
    pub main: Result<Option<Pack>>,
    pub memory: Result<Option<Pack>>,
}

impl ReadablePacks {
    pub fn open(cfg: &Config, db: &Path, memory_root: &Path) -> Self {
        Self {
            main: pack::open_pack_for_reading(db),
            memory: if cfg.memory.enabled {
                pack::open_pack_for_reading(&memory::pack_dir(memory_root))
            } else {
                Ok(None)
            },
        }
    }
}

#[derive(Default)]
pub struct DocumentSections {
    pub sections: Vec<Record>,
    pub nothing_indexed: bool,
    pub index_unreadable: Option<String>,
    pub memory_unreadable: Option<String>,
}

pub fn find_sections(
    packs: &ReadablePacks,
    uri: &str,
    describe: impl Fn(&anyhow::Error) -> String,
) -> DocumentSections {
    let doc_id = Document::new_id(uri);
    let mut found = DocumentSections {
        nothing_indexed: !matches!(&packs.main, Ok(Some(p)) if p.rows() > 0),
        ..DocumentSections::default()
    };
    match sections_in(&packs.main, &doc_id, &describe) {
        Ok(sections) => found.sections = sections,
        Err(e) => found.index_unreadable = Some(e),
    }
    if found.sections.is_empty() {
        match sections_in(&packs.memory, &doc_id, |e| format!("{e:#}")) {
            Ok(sections) => found.sections = sections,
            Err(e) => found.memory_unreadable = Some(e),
        }
    }
    found
}

fn sections_in(
    opened: &Result<Option<Pack>>,
    doc_id: &str,
    describe: impl Fn(&anyhow::Error) -> String,
) -> Result<Vec<Record>, String> {
    match opened {
        Ok(Some(pack)) => pack.document_sections(doc_id).map_err(|e| describe(&e)),
        Ok(None) => Ok(Vec::new()),
        Err(e) => Err(describe(e)),
    }
}
