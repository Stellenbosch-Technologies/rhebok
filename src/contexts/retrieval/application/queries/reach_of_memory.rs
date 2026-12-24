use super::explain_search::failure_message;
use crate::contexts::corpus::QueryPriority;
use crate::contexts::memory::view_memories::readable_memories;
use crate::contexts::retrieval::retrieve_for_profile;
use crate::shared::domain::config::{Config, Surface};
use crate::shared::domain::dashboard_error::DashboardError;

#[derive(Debug, Clone, serde::Serialize)]
pub struct ReachedDocument {
    pub doc_id: String,
    pub title: String,
    pub uri: String,
    pub relevance: f32,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MemoryReach {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reach: Option<Vec<ReachedDocument>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl MemoryReach {
    fn failed(message: impl Into<String>) -> Self {
        Self {
            reach: None,
            error: Some(message.into()),
        }
    }
}

pub fn reach_of_memory(cfg: &Config, id: &str) -> Result<MemoryReach, DashboardError> {
    if id.trim().is_empty() {
        return Ok(MemoryReach::failed("no id given"));
    }
    let all = match readable_memories(cfg) {
        Ok(all) => all,
        Err(reason) => return Ok(MemoryReach::failed(reason)),
    };
    let Some(m) = all.iter().find(|m| m.id == id) else {
        return Ok(MemoryReach::failed(format!("no memory with id `{id}`")));
    };
    let surface = Surface::Hook;
    let profile = cfg.profile_for(surface);
    let threshold = cfg.surface(surface).threshold;
    let _priority = QueryPriority::announce(&Config::db_path());
    let retriever = retrieve_for_profile(cfg, surface, &profile)?;
    match retriever.search_gated(&m.text, &profile, threshold) {
        Ok(hits) => Ok(MemoryReach {
            reach: Some(
                hits.iter()
                    .filter(|h| h.source_type != "memory")
                    .map(|h| ReachedDocument {
                        doc_id: h.doc_id.clone(),
                        title: h.title.clone(),
                        uri: h.uri.clone(),
                        relevance: h.relevance.value(),
                    })
                    .collect(),
            ),
            error: None,
        }),
        Err(e) => failure_message(e)
            .map(MemoryReach::failed)
            .map_err(DashboardError::from),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disabled_memory_store_refuses_a_reach_by_name() {
        let mut cfg = crate::shared::domain::config::Config::default();
        cfg.memory.enabled = false;
        let v = reach_of_memory(&cfg, "abc").unwrap();
        assert_eq!(
            v.error.as_deref(),
            Some(crate::contexts::memory::DISABLED),
            "a disabled store must refuse a reach the way it refuses a listing: {v:?}"
        );
    }
}
