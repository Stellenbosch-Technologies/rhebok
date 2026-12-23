use anyhow::Result;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Usage {
    pub first_seen: i64,
    pub last_used: Option<i64>,
}

pub type Map = HashMap<String, Usage>;

fn log_path(db: &Path) -> PathBuf {
    db.with_extension(format!("usage.{}", std::process::id()))
}

fn map_path(db: &Path) -> PathBuf {
    db.with_extension("usage.json")
}

pub fn record(db: &Path, doc_ids: &[String]) {
    let distinct: BTreeSet<&str> = doc_ids
        .iter()
        .map(String::as_str)
        .filter(|id| !id.is_empty() && !id.contains('\n'))
        .collect();
    if distinct.is_empty() {
        return;
    }
    let ts = crate::memory::now_secs();
    let lines: String = distinct.iter().map(|id| format!("{ts} {id}\n")).collect();
    let path = log_path(db);
    let open = || {
        std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(&path)
    };
    let _ = open().and_then(|file| append_record(file, open, lines.as_bytes()));
}

fn append_record(
    mut file: std::fs::File,
    open: impl Fn() -> std::io::Result<std::fs::File>,
    lines: &[u8],
) -> std::io::Result<()> {
    file.lock()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        while file.metadata()?.nlink() == 0 {
            drop(file);
            file = open()?;
            file.lock()?;
        }
    }
    #[cfg(not(unix))]
    let _ = open;
    file.write_all(lines)
}

pub fn record_hits(db: &Path, hits: &[crate::store::Hit]) {
    let ids: Vec<String> = hits.iter().map(|h| h.doc_id.clone()).collect();
    record(db, &ids);
}

pub fn load(db: &Path) -> Result<Map> {
    match std::fs::read(map_path(db)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(e.into()),
    }
}

fn pending_logs(db: &Path) -> Result<Vec<PathBuf>> {
    let dir = db.parent().unwrap_or(Path::new("."));
    let stem = db.file_name().and_then(|s| s.to_str()).unwrap_or("db");
    let prefix = format!("{stem}.usage.");
    let mut logs = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.strip_prefix(&prefix)) else {
            continue;
        };
        if !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()) {
            logs.push(entry.path());
        }
    }
    Ok(logs)
}

fn save(db: &Path, map: &Map) -> Result<()> {
    let tmp = db.with_extension(format!("usage.json.{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(map)?)?;
    std::fs::rename(&tmp, map_path(db))?;
    Ok(())
}

pub fn fold(db: &Path) -> Result<usize> {
    let mut logs = pending_logs(db)?;
    if logs.is_empty() {
        return Ok(0);
    }
    let mut map = load(db)?;
    logs.sort_unstable();
    let mut folded = 0;
    for batch in logs.chunks(16) {
        folded += fold_batch(db, &mut map, batch)?;
    }
    Ok(folded)
}

fn fold_batch(db: &Path, map: &mut Map, logs: &[PathBuf]) -> Result<usize> {
    let mut folded = 0;
    let mut locked = Vec::with_capacity(logs.len());
    for path in logs {
        let mut log = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)?;
        log.lock()?;
        let mut text = String::new();
        log.read_to_string(&mut text)?;
        for line in text.lines() {
            let Some((ts, id)) = line.split_once(' ') else {
                continue;
            };
            let Ok(ts) = ts.parse::<i64>() else {
                continue;
            };
            let usage = map.entry(id.to_string()).or_insert(Usage {
                first_seen: ts,
                last_used: None,
            });
            usage.first_seen = usage.first_seen.min(ts);
            usage.last_used = Some(usage.last_used.map_or(ts, |prev| prev.max(ts)));
            folded += 1;
        }
        locked.push((path, log));
    }
    if folded > 0 {
        save(db, map)?;
    }
    for (path, log) in locked {
        log.set_len(0)?;
        let pid = path
            .extension()
            .and_then(|s| s.to_str())
            .and_then(|s| s.parse().ok());
        if pid.is_some_and(|pid| !crate::index::pid_is_alive(pid)) {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(folded)
}

pub fn retain_indexed(db: &Path, indexed: &HashSet<String>) -> Result<usize> {
    let mut map = load(db)?;
    let before = map.len();
    map.retain(|doc_id, _| indexed.contains(doc_id));
    let dropped = before - map.len();
    if dropped > 0 {
        save(db, &map)?;
    }
    Ok(dropped)
}

pub fn pending(db: &Path) -> usize {
    pending_logs(db)
        .unwrap_or_default()
        .iter()
        .filter_map(|log| std::fs::read_to_string(log).ok())
        .map(|text| text.lines().count())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completed_batches_survive_a_later_read_error() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        for pid in 100..116 {
            std::fs::write(
                db.with_extension(format!("usage.{pid}")),
                format!("1 doc-{pid}\n"),
            )
            .unwrap();
        }
        let bad = db.with_extension("usage.999");
        std::fs::write(&bad, [255]).unwrap();
        assert!(fold(&db).is_err());
        assert_eq!(load(&db).unwrap().len(), 16);
        std::fs::write(&bad, "2 last\n").unwrap();
        assert_eq!(fold(&db).unwrap(), 1);
        assert_eq!(load(&db).unwrap().len(), 17);
    }

    #[test]
    #[cfg(unix)]
    fn writer_reopens_a_log_unlinked_before_it_got_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.usage.42");
        let open = || {
            std::fs::OpenOptions::new()
                .create(true)
                .read(true)
                .append(true)
                .open(&path)
        };
        let old = open().unwrap();
        std::fs::remove_file(&path).unwrap();
        append_record(old, open, b"1 reused\n").unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "1 reused\n");
    }

    #[test]
    fn only_documents_the_index_still_holds_keep_their_usage() {
        let t = tempfile::tempdir().unwrap();
        let db = t.path().join("db");
        let long_unused = Usage {
            first_seen: 1,
            last_used: Some(1),
        };
        let map: Map = [
            ("still-indexed".to_string(), long_unused),
            ("gone".to_string(), long_unused),
        ]
        .into_iter()
        .collect();
        save(&db, &map).unwrap();

        let indexed: HashSet<String> = ["still-indexed".to_string()].into_iter().collect();
        assert_eq!(retain_indexed(&db, &indexed).unwrap(), 1);

        let reloaded = load(&db).unwrap();
        assert_eq!(reloaded.get("still-indexed"), Some(&long_unused));
        assert!(!reloaded.contains_key("gone"));
    }
}
