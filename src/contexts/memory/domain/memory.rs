use super::error::{MemoryAmbiguous, MemoryNotFound};
use crate::shared::domain::memory_facts::{MemoryFacts, MemoryKind, Origin};
use crate::shared::domain::model::{Document, SourceType};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

pub const MIN_TEXT_CHARS: usize = 10;

pub const MAX_TEXT_CHARS: usize = 2000;

pub const TITLE_CHARS: usize = 80;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryMeta {
    #[serde(flatten)]
    pub facts: MemoryFacts,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Memory {
    pub id: String,
    pub uri: String,
    pub doc_id: String,
    pub title: String,
    pub text: String,
    pub facts: MemoryFacts,
}

#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub kind: Option<MemoryKind>,
    pub project: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Saved {
        id: String,
    },
    Replaced {
        id: String,
        previous: String,
        previous_title: String,
    },
    Duplicate {
        of: String,
    },
    Rejected(String),
}

impl Outcome {
    pub fn describe(&self, kind: MemoryKind) -> String {
        match self {
            Outcome::Saved { id } => format!("Saved {} {id}.", kind.as_str()),
            Outcome::Replaced {
                id,
                previous,
                previous_title,
            } => {
                format!(
                    "Saved {} {id}, replacing {previous} (\"{previous_title}\") which said \
                     nearly the same thing.",
                    kind.as_str()
                )
            }
            Outcome::Duplicate { of } => format!("Not saved: duplicate of {} {of}.", kind.as_str()),
            Outcome::Rejected(why) => format!("Not saved: {why}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportRow {
    pub kind: MemoryKind,
    pub text: String,
    pub title: String,
    #[serde(default)]
    pub project: Option<String>,
    pub confidence: u8,
    pub origin: Origin,
    pub created: i64,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub source_hash: Option<String>,
    #[serde(default)]
    pub source_stamp: Option<String>,
}

pub fn memory_id(kind: MemoryKind, text: &str) -> String {
    let mut h = Sha256::new();
    h.update(kind.as_str().as_bytes());
    h.update(b"|");
    h.update(text.trim().as_bytes());
    hex::encode(&h.finalize()[..6])
}

pub fn uri_for(kind: MemoryKind, id: &str) -> String {
    format!("memory://{}/{id}", kind.as_str())
}

pub fn id_from_uri(uri: &str) -> Option<&str> {
    uri.strip_prefix("memory://")?.split('/').nth(1)
}

pub fn ymd(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn summary_title(text: &str) -> String {
    let first = text
        .trim()
        .split(['.', '\n', '!', '?'])
        .next()
        .unwrap_or("")
        .trim();
    let mut out: String = first.chars().take(TITLE_CHARS).collect();
    if first.chars().count() > TITLE_CHARS {
        out.push('…');
    }
    if out.is_empty() {
        "memory".to_string()
    } else {
        out
    }
}

pub fn carried_title(target: &Memory, new_text: &str) -> String {
    if target.title == summary_title(&target.text) {
        summary_title(new_text)
    } else {
        target.title.clone()
    }
}

pub fn resolve_among(all: &[Memory], id: &str) -> Result<Memory> {
    let id = id.trim();
    if id.is_empty() {
        return Err(MemoryNotFound(String::new()).into());
    }
    let matches: Vec<&Memory> = all.iter().filter(|m| m.id.starts_with(id)).collect();
    match matches.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(MemoryNotFound(id.to_string()).into()),
        many => Err(MemoryAmbiguous {
            id: id.to_string(),
            matches: many.len(),
        }
        .into()),
    }
}

pub fn document_of(uri: &str, title: &str, text: &str, facts: MemoryFacts) -> Document {
    let mut document = Document::new(SourceType::Memory, uri, title, text);
    let text = text.to_string();
    document.meta = serde_json::json!({ "memory": MemoryMeta { facts, text } });
    document
}
