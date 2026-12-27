use crate::contexts::embedding::chat;
use crate::shared::domain::config::Config;
use crate::shared::domain::model;
use crate::shared::infrastructure::index_paths::IndexPaths;
use crate::shared::infrastructure::store::IndexReader;

#[derive(Default)]
pub struct SummaryOutcome {
    failed: std::sync::atomic::AtomicBool,
    made: std::sync::atomic::AtomicUsize,
}

impl SummaryOutcome {
    pub(crate) fn record(&self, failed: bool, made: usize) {
        use std::sync::atomic::Ordering;
        if failed {
            self.failed.store(true, Ordering::SeqCst);
        }
        self.made.fetch_add(made, Ordering::SeqCst);
    }

    pub fn failed(&self) -> bool {
        self.failed.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn made(&self) -> usize {
        self.made.load(std::sync::atomic::Ordering::SeqCst)
    }
}

const SUMMARY_RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

pub fn summary_retry_path(db: &std::path::Path) -> std::path::PathBuf {
    IndexPaths::of(db).summaries_failed()
}

pub(crate) fn summaries_failed_recently(db: &std::path::Path) -> Option<std::time::Duration> {
    let failed_at: u64 = std::fs::read_to_string(summary_retry_path(db))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    let ago = unix_now().saturating_sub(failed_at);
    (ago < SUMMARY_RETRY_AFTER.as_secs()).then(|| std::time::Duration::from_secs(ago))
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn note_summary_failure(db: &std::path::Path) {
    let _ = std::fs::write(summary_retry_path(db), unix_now().to_string());
}

pub(crate) fn record_summary_outcome(db: &std::path::Path, outcome: &SummaryOutcome) {
    if outcome.failed() {
        note_summary_failure(db);
    } else if outcome.made() > 0 {
        let _ = std::fs::remove_file(summary_retry_path(db));
    }
}

pub(crate) fn reread_files_whose_summary_differs(
    cfg: &Config,
    live: &std::path::Path,
    stamps: &mut std::collections::HashMap<String, String>,
) {
    let Ok(store) = IndexReader::open(live, cfg.embed.dimensions) else {
        return;
    };
    let Ok(flags) = store.summary_flags() else {
        return;
    };
    drop(store);
    let mut to_summarize = Vec::new();
    let mut to_strip = Vec::new();
    for flag in flags.into_values() {
        let wanted = model::wants_a_summary(&cfg.embed, flag.chunks);
        if flag.summarized == wanted {
            continue;
        }
        if wanted {
            to_summarize.push(flag.uri);
        } else {
            to_strip.push(flag.uri);
        }
    }
    for uri in to_strip {
        stamps.remove(&uri);
    }
    if to_summarize.is_empty() {
        return;
    }
    if let Some(ago) = summaries_failed_recently(live) {
        let wait = SUMMARY_RETRY_AFTER
            .saturating_sub(ago)
            .as_secs()
            .div_ceil(3600);
        eprintln!(
            "rhebok: {} file(s) have no summary yet; `{}` failed at the last attempt, so \
             rhebok tries again in about {wait} hour(s)",
            to_summarize.len(),
            cfg.embed.enrich_model,
        );
        return;
    }
    if !chat::chat_model_answers(&cfg.embed) {
        note_summary_failure(live);
        eprintln!(
            "rhebok: {} file(s) have no summary yet; `{}` at {} did not answer, so rhebok \
             tries again in {} hours",
            to_summarize.len(),
            cfg.embed.enrich_model,
            cfg.embed.ollama_url,
            SUMMARY_RETRY_AFTER.as_secs() / 3600
        );
        return;
    }
    for uri in to_summarize {
        stamps.remove(&uri);
    }
}
