use super::DashboardError;
use crate::config::Config;

#[derive(Debug, Clone, Default)]
pub struct SearchQuery {
    pub q: String,
    pub tier: Option<u8>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SearchOutcome {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(flatten)]
    pub explain: Option<crate::retrieve::Explain>,
}

impl SearchOutcome {
    fn failed(message: impl Into<String>) -> Self {
        Self {
            error: Some(message.into()),
            explain: None,
        }
    }
}

pub fn search(cfg: &Config, q: &SearchQuery) -> Result<SearchOutcome, DashboardError> {
    if q.q.trim().is_empty() {
        return Ok(SearchOutcome::failed("empty query"));
    }
    let surface = crate::config::Surface::Hook;
    let profile = q
        .tier
        .map(|t| cfg.tier(t))
        .unwrap_or_else(|| cfg.profile_for(surface));
    let threshold = cfg.surface(surface).threshold;
    let max_tokens = cfg.surface(surface).max_tokens;
    let _priority = crate::index::QueryPriority::announce(&Config::db_path());
    let retriever = match crate::contexts::retrieval::retrieve_for_profile(cfg, surface, &profile) {
        Ok(r) => r,
        Err(e) => return refusal_or_outage(e),
    };
    match retriever.search_explained(&q.q, &profile, threshold, max_tokens) {
        Ok(explain) => Ok(SearchOutcome {
            error: None,
            explain: Some(explain),
        }),
        Err(e) => refusal_or_outage(e),
    }
}

fn refusal_or_outage(e: anyhow::Error) -> Result<SearchOutcome, DashboardError> {
    failure_message(e)
        .map(SearchOutcome::failed)
        .map_err(DashboardError::from)
}

pub(in crate::dashboard) fn failure_message(e: anyhow::Error) -> Result<String, anyhow::Error> {
    if e.downcast_ref::<crate::embed::EmbedUnavailable>().is_some() {
        return Ok("embedding model unavailable".to_string());
    }
    if let Some(refused) = e.downcast_ref::<crate::shared::infrastructure::pack::PackRefused>() {
        return Ok(refused.to_string());
    }
    Err(e)
}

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

pub fn reach(cfg: &Config, id: &str) -> Result<MemoryReach, DashboardError> {
    if id.trim().is_empty() {
        return Ok(MemoryReach::failed("no id given"));
    }
    let all = match super::memories::readable_memories(cfg) {
        Ok(all) => all,
        Err(reason) => return Ok(MemoryReach::failed(reason)),
    };
    let Some(m) = all.iter().find(|m| m.id == id) else {
        return Ok(MemoryReach::failed(format!("no memory with id `{id}`")));
    };
    let surface = crate::config::Surface::Hook;
    let profile = cfg.profile_for(surface);
    let threshold = cfg.surface(surface).threshold;
    let _priority = crate::index::QueryPriority::announce(&Config::db_path());
    let retriever = crate::contexts::retrieval::retrieve_for_profile(cfg, surface, &profile)?;
    match retriever.search_gated(&m.text, &profile, threshold) {
        Ok(hits) => Ok(MemoryReach {
            reach: Some(
                hits.iter()
                    .filter(|h| h.source_type != "memory")
                    .map(|h| ReachedDocument {
                        doc_id: h.doc_id.clone(),
                        title: h.title.clone(),
                        uri: h.uri.clone(),
                        relevance: h.relevance,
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
    fn only_an_embedding_failure_gets_the_banner_a_store_failure_gets_a_503() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("graph.kz"), b"not a database").unwrap();
        let store_err = crate::shared::infrastructure::store::IndexReader::open(dir.path(), 4)
            .err()
            .expect("a file that is not a database must not open");

        let out = refusal_or_outage(store_err);
        let err = out.expect_err("a store failure must propagate to the 503 path");
        assert!(matches!(err, DashboardError::Unavailable(_)), "{err:?}");
        assert!(
            !format!("{err:?}").contains("embedding"),
            "a store failure must not be described as an embedding one: {err:?}"
        );

        let embed_err = crate::embed::EmbedUnavailable(anyhow::anyhow!(
            "error sending request for url (http://127.0.0.1:11434/api/embed)"
        ));
        let out = refusal_or_outage(anyhow::Error::new(embed_err))
            .expect("an embedding outage is a 200 with a payload, not an HTTP error");
        assert_eq!(out.error.as_deref(), Some("embedding model unavailable"));

        let refused = crate::shared::infrastructure::pack::PackRefused(anyhow::anyhow!(
            "this index predates the retrieval pack and can no longer be searched \
             directly — run `rhebok index --compact` to rebuild the pack from the rows \
             you already have (no re-embedding), or `rhebok index --reindex` to rebuild \
             from source"
        ));
        let message = refused.to_string();
        let out = refusal_or_outage(anyhow::Error::new(refused)).expect(
            "a pack refusal is a stable state, not a hiccup — it must be a 200 with a payload, \
             not the 503 a client retries and reports as busy",
        );
        assert_eq!(
            out.error.as_deref(),
            Some(message.as_str()),
            "the dashboard must show the refusal's OWN message, not a generic banner"
        );
    }

    #[test]
    fn a_disabled_memory_store_refuses_a_reach_by_name() {
        let mut cfg = crate::config::Config::default();
        cfg.memory.enabled = false;
        let v = reach(&cfg, "abc").unwrap();
        assert_eq!(
            v.error.as_deref(),
            Some(crate::contexts::memory::DISABLED),
            "a disabled store must refuse a reach the way it refuses a listing: {v:?}"
        );
    }
}
