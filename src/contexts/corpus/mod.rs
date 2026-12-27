mod application;
mod domain;
mod infrastructure;

pub use crate::index::{an_index_run_is_in_progress, backfill_is_running, pid_is_alive, IndexLock};
pub use application::commands::add_document::{add_document, AddedDocument};
pub use application::commands::backfill_vectors::backfill_vectors;
pub use application::commands::run_index::{index_now, run_index};
pub use domain::chunk;
pub use domain::index_run::{IndexPhase, IndexRun, OcrPass, RebuildMode};
pub use domain::index_stats::{BackfillStats, IndexStats};
pub use infrastructure::compact::{copy_snapshot, dir_size, read_source_for_test, SourceSnapshot};
pub use infrastructure::discover::{
    discover, discover_counting, discover_stat_first, discover_stat_first_at,
    discover_stat_first_with, Deferral, Discovered,
};
pub use infrastructure::document_summaries::{summary_retry_path, SummaryOutcome};
pub(crate) use infrastructure::extraction_stamp::load_extraction_stamp;
pub use infrastructure::extraction_stamp::{
    extraction_stamp_path, ExtractionStamp, EXTRACTOR_STAMP,
};
pub use infrastructure::indexer::{ensure_model_matches, Indexer};
pub use infrastructure::progress::RecognitionProgress;
pub use infrastructure::query_markers::{
    a_query_was_seen_within, query_marker_path, sweep_dead_query_markers, QueryPriority,
};
pub use infrastructure::reindex::lower_priority;
pub use infrastructure::scopes::rescope;
pub use infrastructure::stamps::last_index_age;
pub(crate) use infrastructure::stamps::stamp;
pub use infrastructure::{enrich, ignore_preview, index_runs, loaders, usage};

pub mod entities {
    pub use super::domain::entities::*;
    pub use super::infrastructure::entity_names::match_entities;
}
