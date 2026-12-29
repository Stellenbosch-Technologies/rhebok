use super::memory_repository::acquire_lock;
use crate::shared::domain::session_agent::SessionAgent;
use crate::shared::infrastructure::files::replace_file;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

const LEDGER_FILE: &str = "distill-ledger.json";

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Distilled,
    Declined(String),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Entry {
    pub source_hash: String,
    pub source_stamp: Option<String>,
    pub model: String,
    pub verdict: Verdict,
    pub at: i64,
}

pub fn read(root: &Path) -> BTreeMap<String, Entry> {
    std::fs::read_to_string(root.join(LEDGER_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn record(root: &Path, uri: &str, entry: Entry) -> Result<()> {
    let _lock = acquire_lock(root)?;
    let mut ledger = read(root);
    ledger.retain(|uri, _| SessionAgent::path_of(uri).is_some_and(Path::exists));
    ledger.insert(uri.to_string(), entry);
    let bytes = serde_json::to_vec_pretty(&ledger)?;
    replace_file(&root.join(LEDGER_FILE), &bytes, None).context("write the distillation ledger")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn transcript(dir: &Path, name: &str) -> (PathBuf, String) {
        let path = dir.join(name);
        std::fs::write(&path, "{}").unwrap();
        let uri = SessionAgent::ClaudeCode.uri_for(&path);
        (path, uri)
    }

    fn declined() -> Entry {
        Entry {
            source_hash: "a hash".into(),
            source_stamp: None,
            model: "a model".into(),
            verdict: Verdict::Declined("trivial".into()),
            at: 1_700_000_000,
        }
    }

    #[test]
    fn a_deleted_transcript_leaves_the_ledger_at_the_next_write() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("memory");
        let (deleted, deleted_uri) = transcript(dir.path(), "deleted.jsonl");
        let (_, kept_uri) = transcript(dir.path(), "kept.jsonl");
        let (_, new_uri) = transcript(dir.path(), "new.jsonl");
        record(&root, &deleted_uri, declined()).unwrap();
        record(&root, &kept_uri, declined()).unwrap();
        std::fs::remove_file(deleted).unwrap();
        record(&root, &new_uri, declined()).unwrap();
        let uris: Vec<String> = read(&root).into_keys().collect();
        assert_eq!(uris, [kept_uri, new_uri]);
    }

    #[test]
    fn writers_at_the_same_time_lose_no_entry() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("memory");
        let uris: Vec<String> = (0..4)
            .map(|n| transcript(dir.path(), &format!("{n}.jsonl")).1)
            .collect();
        let start = std::sync::Barrier::new(uris.len());
        std::thread::scope(|scope| {
            for uri in &uris {
                scope.spawn(|| {
                    start.wait();
                    record(&root, uri, declined()).unwrap();
                });
            }
        });
        assert_eq!(read(&root).into_keys().collect::<Vec<_>>(), uris);
    }
}
