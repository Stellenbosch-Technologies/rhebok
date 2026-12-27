use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fmt;

/// Semantic similarity in [0,1]. Drives the injection GATE and the final order.
///
/// Rank values cannot serve this purpose: RRF's maximum is about 0.049, so any
/// human-meaningful threshold (0.55, 0.4) rejects every hit and the prompt
/// hook silently injects nothing, forever, with no error. Vector search sets
/// this from the cosine similarity it already computes; BM25 and graph
/// expansion have no similarity of their own and leave it `UNMEASURED`; fusion
/// keeps the MAX across merged duplicates.
#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Relevance(f32);

/// Rank value. Drives ORDER among candidates, never the gate. Not comparable
/// across pipelines: RRF sums land in ~0.015-0.049, a reranked hit is exactly
/// 1.0 or 0.0, and a BM25 score is unbounded.
#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FusionScore(f32);

impl Relevance {
    pub const UNMEASURED: Relevance = Relevance(0.0);

    pub const fn new(similarity: f32) -> Self {
        Self(similarity)
    }

    pub const fn value(self) -> f32 {
        self.0
    }

    pub fn is_measured(self) -> bool {
        self.0 > 0.0
    }

    pub fn weighted_by(self, weight: f32) -> Self {
        Self(self.0 * weight)
    }

    pub fn clears(self, gate: f32) -> bool {
        self.0 >= gate
    }

    pub fn strongest_first(self, other: Self) -> Ordering {
        descending(self.0, other.0)
    }
}

impl FusionScore {
    pub const fn new(rank_value: f32) -> Self {
        Self(rank_value)
    }

    pub const fn value(self) -> f32 {
        self.0
    }

    pub fn strongest_first(self, other: Self) -> Ordering {
        descending(self.0, other.0)
    }
}

fn descending(a: f32, b: f32) -> Ordering {
    b.partial_cmp(&a).unwrap_or(Ordering::Equal)
}

impl fmt::Display for Relevance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl fmt::Display for FusionScore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_scores_are_written_to_json_as_plain_numbers() {
        let written = serde_json::json!({
            "relevance": Relevance::new(0.75),
            "score": FusionScore::new(0.5),
        });
        assert_eq!(written.to_string(), r#"{"relevance":0.75,"score":0.5}"#);
    }

    #[test]
    fn a_requested_precision_reaches_the_number() {
        assert_eq!(format!("{:.3}", Relevance::new(0.83)), "0.830");
    }

    #[test]
    fn a_relevance_exactly_on_the_gate_clears_it() {
        assert!(Relevance::new(0.7).clears(0.7));
        assert!(!Relevance::new(0.69).clears(0.7));
        assert!(!Relevance::UNMEASURED.is_measured());
    }
}
