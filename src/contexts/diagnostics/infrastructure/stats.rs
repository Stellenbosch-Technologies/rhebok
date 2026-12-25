use crate::contexts::evaluation::bench;
use crate::contexts::memory;
use crate::shared::domain::config::{self, Config};
use crate::shared::domain::dashboard_error::DashboardError;
use crate::shared::domain::skip::{self, Skip};
use crate::shared::infrastructure::index_paths::IndexPaths;
use crate::shared::infrastructure::store::{self, IndexReader};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, serde::Serialize)]
pub struct Tiers {
    pub hook: u8,
    pub mcp: u8,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Stats {
    pub documents: i64,
    pub chunks: i64,
    pub by_source: HashMap<String, u32>,
    pub sessions_by_agent: BTreeMap<String, u32>,
    pub model: Option<String>,
    pub skipped: Vec<Skip>,
    pub skipped_ignored: usize,
    pub ocr_pending: Vec<String>,
    pub bench: Option<Vec<bench::BenchTier>>,
    pub bench_provenance: Option<bench::Provenance>,
    pub bench_at: Option<u64>,
    pub tiers: Tiers,
    pub hook_threshold: f32,
    pub memory: BTreeMap<String, usize>,
}

pub fn stats(cfg: &Config) -> Result<Stats, DashboardError> {
    let db = Config::db_path();
    let (snap, by_source, sessions_by_agent) = if IndexPaths::of(&db).has_no_index_yet() {
        (
            store::StatusSnapshot {
                documents: 0,
                chunks: 0,
                model: None,
                skipped: Vec::new(),
                ocr_pending: Vec::new(),
                vectors_pending: 0,
            },
            Default::default(),
            Default::default(),
        )
    } else {
        let store = IndexReader::open(&db, cfg.embed.dimensions)?;
        (
            store.status_snapshot(),
            store.counts_by_source().unwrap_or_default(),
            store.counts_sessions_by_agent().unwrap_or_default(),
        )
    };
    let (skipped, skipped_ignored) = skip::split_ignored(snap.skipped, &cfg.ignore);
    let report_path = bench::report_path();
    let report = bench::read_report_at(&report_path);
    let bench_at = std::fs::metadata(&report_path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs());
    let (bench, bench_provenance) = match report {
        Some(r) => (Some(r.tiers), r.provenance),
        None => (None, None),
    };
    Ok(Stats {
        documents: snap.documents,
        chunks: snap.chunks,
        by_source,
        sessions_by_agent,
        model: snap.model,
        skipped,
        skipped_ignored,
        ocr_pending: snap.ocr_pending,
        bench,
        bench_provenance,
        bench_at,
        tiers: Tiers {
            hook: cfg.quality_for(config::Surface::Hook),
            mcp: cfg.quality_for(config::Surface::Mcp),
        },
        hook_threshold: cfg.hook.threshold,
        memory: memory::CountMemoriesHandler::new(&memory::MemoryReader::at_default_root())
            .handle()
            .unwrap_or_default()
            .into_iter()
            .map(|(k, n)| (k.as_str().to_string(), n))
            .collect(),
    })
}
