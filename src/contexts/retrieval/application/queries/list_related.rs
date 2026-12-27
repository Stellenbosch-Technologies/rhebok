use crate::contexts::retrieval::infrastructure::indexed_documents::related_to;
use crate::shared::domain::config::Config;
use crate::shared::domain::hit::Hit;
use anyhow::Result;

pub fn list_related(cfg: &Config, uri: &str) -> Result<Vec<Hit>> {
    related_to(cfg, uri)
}
