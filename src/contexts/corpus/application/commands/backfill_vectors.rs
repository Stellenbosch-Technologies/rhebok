use crate::contexts::corpus::domain::index_stats::BackfillStats;
use crate::contexts::corpus::infrastructure::backfill;
use crate::shared::domain::config::Config;
use anyhow::Result;
use std::time::Duration;

pub fn backfill_vectors(cfg: &Config, budget: Duration) -> Result<BackfillStats> {
    backfill::backfill_vectors(cfg, budget)
}
