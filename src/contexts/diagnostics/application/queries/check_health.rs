use crate::contexts::diagnostics::infrastructure::doctor::{self, SearchIsReady};
use crate::shared::domain::config::Config;
use anyhow::Result;

pub fn check_health(cfg: &Config, search_is_ready: SearchIsReady) -> Result<bool> {
    doctor::run(cfg, search_is_ready)
}
