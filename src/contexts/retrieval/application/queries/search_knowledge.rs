use crate::contexts::retrieval::connected::Connected;
use crate::contexts::retrieval::domain::follow_up::FollowUp;
use crate::contexts::retrieval::{Retriever, StageReport};
use crate::shared::domain::config::Profile;
use crate::shared::domain::hit::Hit;
use anyhow::Result;

pub struct FoundKnowledge {
    pub hits: Vec<Hit>,
    pub connected: Vec<Connected>,
    pub links_unavailable: Option<anyhow::Error>,
    pub report: StageReport,
    pub follow_ups: Vec<FollowUp>,
}

pub fn search_knowledge(
    retriever: &Retriever,
    query: &str,
    profile: &Profile,
    gate: f32,
    follow_links: bool,
) -> Result<FoundKnowledge> {
    let (hits, report) = retriever.search_gated_with_report(query, profile, gate)?;
    let linked = if follow_links {
        retriever.connected_notes(&hits, &report)
    } else {
        Ok(Vec::new())
    };
    let (connected, links_unavailable) = match linked {
        Ok(connected) => (connected, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let shown = hits
        .iter()
        .chain(connected.iter().map(|c| &c.hit))
        .map(|h| h.doc_id.clone())
        .collect();
    Ok(FoundKnowledge {
        hits,
        connected,
        links_unavailable,
        report,
        follow_ups: vec![FollowUp::RecordUsage(shown)],
    })
}
