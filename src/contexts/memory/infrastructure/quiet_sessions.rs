use crate::config::Config;
use crate::contexts::memory::domain::session_digest::distill_input;
use crate::loaders::transcript::SessionRoots;
use crate::shared::domain::model::Document;
use crate::shared::domain::session_agent::SessionAgent;
use anyhow::Result;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const MIN_TRANSCRIPT_BYTES: u64 = 4096;

pub fn distillable<'a>(cfg: &Config, roots: &'a SessionRoots) -> Vec<(SessionAgent, &'a Path)> {
    let mut out = vec![(SessionAgent::ClaudeCode, roots.claude_code.as_path())];
    if cfg.index_codex_sessions {
        out.push((SessionAgent::Codex, roots.codex.as_path()));
    }
    out
}

pub struct Known {
    pub source_hash: String,
    pub created: i64,
    pub source_stamp: Option<String>,
}

pub fn candidates(
    sessions: &[(SessionAgent, &Path)],
    after_hours: f32,
    known: &HashMap<String, Known>,
) -> Result<Vec<(PathBuf, Document)>> {
    let mut out = Vec::new();
    for (agent, transcripts) in sessions {
        candidates_in(*agent, transcripts, after_hours, known, &mut out);
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn candidates_in(
    agent: SessionAgent,
    transcripts: &Path,
    after_hours: f32,
    known: &HashMap<String, Known>,
    out: &mut Vec<(PathBuf, Document)>,
) {
    if !transcripts.exists() {
        return;
    }
    let min_age = std::time::Duration::from_secs_f32(after_hours.max(0.0) * 3600.0);
    for entry in ignore::WalkBuilder::new(transcripts).build().flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let Ok(meta) = p.metadata() else { continue };
        if meta.len() < MIN_TRANSCRIPT_BYTES {
            continue;
        }
        let quiet = meta
            .modified()
            .ok()
            .and_then(|m| m.elapsed().ok())
            .unwrap_or_default();
        if quiet < min_age {
            continue;
        }
        if let (Some(stamp), Ok(canon)) = (crate::index::stamp(p), p.canonicalize()) {
            let uri = agent.uri_for(&canon);
            if known
                .get(&uri)
                .and_then(|k| k.source_stamp.as_deref())
                .is_some_and(|known_stamp| known_stamp == stamp)
            {
                continue;
            }
        }
        let Ok((doc, turns)) = agent.load_session_with_turns(p) else {
            continue;
        };
        if known
            .get(&doc.uri)
            .is_some_and(|k| k.source_hash == doc.content_hash)
        {
            continue;
        }
        if distill_input(&turns).is_empty() {
            continue;
        }
        out.push((p.to_path_buf(), doc));
    }
}
