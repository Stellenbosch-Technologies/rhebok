use crate::contexts::evaluation::domain::bench_report::{SeveralRow, EXTRA_DOCUMENTS};
use crate::contexts::evaluation::domain::golden_set::Case;
use crate::contexts::retrieval;
use crate::shared::domain::config::{Config, Profile, Surface};
use anyhow::{Context, Result};

pub const SEVERAL_TIERS: [u8; 3] = [2, 3, 4];

pub(crate) fn measure_several(
    cfg: &Config,
    retriever: &retrieval::Retriever,
    cases: &[&Case],
    no_graph: bool,
    uri_to_doc: &std::collections::HashMap<String, String>,
) -> Result<Vec<SeveralRow>> {
    let surface = cfg.surface(Surface::Mcp);
    let gate = surface.threshold;
    let mut rows = Vec::with_capacity(cases.len() * SEVERAL_TIERS.len());
    for tier in SEVERAL_TIERS {
        let mut profile = cfg.tier(tier);
        if no_graph {
            profile = without_graph(profile);
        }
        for case in cases {
            let found =
                retriever.search_explained(&case.query, &profile, gate, surface.max_tokens)?;
            let shown: Vec<String> = found.fused.iter().map(|h| h.doc_id.clone()).collect();
            let pool = found
                .stages
                .iter()
                .find(|s| s.name == "fused")
                .context("the search did not record its ranking before the gate")?;
            let extra = next_documents(&pool.hits, &shown, EXTRA_DOCUMENTS);
            let more_direct = extra.len();
            let more = [shown.clone(), extra].concat();
            let missing = |documents: &[String]| -> Vec<String> {
                case.expect_all
                    .iter()
                    .filter(|uri| {
                        uri_to_doc
                            .get(*uri)
                            .is_none_or(|doc| !documents.contains(doc))
                    })
                    .cloned()
                    .collect()
            };
            rows.push(SeveralRow {
                query: case.query.clone(),
                tier: profile.name.to_string(),
                missing_today: missing(&shown),
                missing_more_direct: missing(&more),
                more_direct,
                incomplete: found.degraded
                    || found.vectors_unavailable.is_some()
                    || found.rerank_unavailable.is_some()
                    || found.bm25_unavailable.is_some(),
            });
        }
    }
    Ok(rows)
}

pub fn without_graph(mut p: Profile) -> Profile {
    p.graph = None;
    p
}

pub fn next_documents(pool: &[retrieval::HitSummary], shown: &[String], n: usize) -> Vec<String> {
    let mut next: Vec<String> = Vec::with_capacity(n);
    for hit in pool {
        if next.len() == n {
            break;
        }
        if hit.memory_kind.is_none() && !shown.contains(&hit.doc_id) && !next.contains(&hit.doc_id)
        {
            next.push(hit.doc_id.clone());
        }
    }
    next
}
