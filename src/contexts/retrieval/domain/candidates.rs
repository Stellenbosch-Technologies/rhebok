use crate::shared::domain::hit::Hit;
use std::collections::HashSet;

const MOST_KEYWORD_PLACES: usize = 10;

pub fn worth_reranking(mut hits: Vec<Hit>, keyword_order: &[String], places: usize) -> Vec<Hit> {
    hits.retain(|h| h.relevance.is_measured());
    hits.sort_by(|a, b| {
        a.relevance
            .strongest_first(b.relevance)
            .then_with(|| a.chunk_id.cmp(&b.chunk_id))
    });
    if hits.len() <= places {
        return hits;
    }
    let for_keywords = (places / 4).min(MOST_KEYWORD_PLACES);
    let runners_up: HashSet<&str> = hits[places - for_keywords..]
        .iter()
        .map(|h| h.chunk_id.as_str())
        .collect();
    let by_keyword: HashSet<String> = keyword_order
        .iter()
        .filter(|id| runners_up.contains(id.as_str()))
        .take(for_keywords)
        .cloned()
        .collect();
    let by_relevance = places - by_keyword.len();
    let mut taken = 0;
    hits.retain(|h| {
        by_keyword.contains(&h.chunk_id) || {
            taken += 1;
            taken <= by_relevance
        }
    });
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::domain::scores::{FusionScore, Relevance};

    fn hits(n: usize) -> Vec<Hit> {
        (0..n)
            .map(|i| Hit {
                chunk_id: format!("c{i:02}"),
                doc_id: "d".into(),
                text: String::new(),
                heading_path: String::new(),
                uri: "file:///d.md".into(),
                title: "d".into(),
                page_no: None,
                score: FusionScore::new(0.0),
                relevance: Relevance::new(0.9 - i as f32 * 0.01),
                source_type: "markdown".into(),
                inbound: 0,
                lifecycle: Default::default(),
                last_used: None,
                memory: None,
                mount: None,
                superseded_by: None,
            })
            .collect()
    }

    fn ids(hits: &[Hit]) -> Vec<&str> {
        hits.iter().map(|h| h.chunk_id.as_str()).collect()
    }

    fn owned(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_short_list_is_kept_whole() {
        assert_eq!(worth_reranking(hits(8), &[], 8).len(), 8);
    }

    #[test]
    fn a_quarter_of_the_places_go_to_the_best_keyword_matches_outside_the_strongest() {
        let keyword = owned(&["c01", "c19", "c15", "c17"]);
        let kept = worth_reranking(hits(20), &keyword, 8);
        assert_eq!(
            ids(&kept),
            ["c00", "c01", "c02", "c03", "c04", "c05", "c15", "c19"]
        );
    }

    #[test]
    fn places_no_keyword_match_claims_go_to_the_next_strongest() {
        let kept = worth_reranking(hits(20), &owned(&["c19"]), 8);
        assert_eq!(
            ids(&kept),
            ["c00", "c01", "c02", "c03", "c04", "c05", "c06", "c19"]
        );
        assert_eq!(worth_reranking(hits(20), &[], 8).len(), 8);
    }

    #[test]
    fn a_hit_whose_similarity_was_never_measured_is_left_out() {
        let mut some = hits(3);
        some[1].relevance = Relevance::UNMEASURED;
        assert_eq!(ids(&worth_reranking(some, &[], 8)), ["c00", "c02"]);
    }
}
