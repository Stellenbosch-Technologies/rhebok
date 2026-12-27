use crate::contexts::evaluation::domain::threshold::{spread, Spread};

// ---------------------------------------------------------------------------
// Which stage produced a hit.
// ---------------------------------------------------------------------------

/// Which retrieval stage put a chunk into the final list.
///
/// This exists to test a specific suspicion: that `relevance` is one scale
/// carrying two different kinds of claim. Vector search MEASURES a cosine and
/// returns the chunk because of it. BM25 and graph expansion return a chunk for
/// reasons that are not a cosine at all, and the post-fusion measure stage then
/// backfills one — so for those hits the number the gate reads is an answer to
/// a question nobody asked. If the classes were two populations sharing one
/// scale, splitting them here would show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// Returned by vector search — whatever else also returned it. The
    /// precedence is deliberate: a chunk BM25 also found still had its cosine
    /// measured by the nearest-neighbour search that returned it, so its
    /// relevance is a real measurement and belongs in this class.
    Vector,
    /// BM25 found it and vector search did not, so its relevance was
    /// backfilled by the measure stage.
    Keyword,
    /// Graph expansion only: neither retriever acting on the query returned it.
    Graph,
    /// In the final list and in none of the stage traces. Should stay empty; it
    /// is a bucket rather than an assumption because silently mis-attributing a
    /// hit is the failure this whole table exists to expose.
    Unattributed,
}

impl Origin {
    pub fn label(&self) -> &'static str {
        match self {
            Origin::Vector => "vector",
            Origin::Keyword => "keyword",
            Origin::Graph => "graph",
            Origin::Unattributed => "unattributed",
        }
    }

    pub const ALL: [Origin; 4] = [
        Origin::Vector,
        Origin::Keyword,
        Origin::Graph,
        Origin::Unattributed,
    ];
}

/// Attribute one chunk to the stage that produced it.
///
/// Takes the three chunk-id sets rather than the `StageTrace` list, so the rule
/// can be tested without building a retriever.
pub fn origin_of(
    chunk_id: &str,
    vector: &std::collections::HashSet<String>,
    keyword: &std::collections::HashSet<String>,
    graph: &std::collections::HashSet<String>,
) -> Origin {
    if vector.contains(chunk_id) {
        Origin::Vector
    } else if keyword.contains(chunk_id) {
        Origin::Keyword
    } else if graph.contains(chunk_id) {
        Origin::Graph
    } else {
        Origin::Unattributed
    }
}

/// One calibration hit, with the stage that produced it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OriginSample {
    pub relevance: f32,
    pub origin: Origin,
    /// True when the hit was returned for a case asserting `expect_none`.
    pub negative: bool,
}

/// Per-origin spreads for one class, in `Origin::ALL` order, skipping origins
/// that produced no hits.
pub fn origin_breakdown(samples: &[OriginSample], negative: bool) -> Vec<(Origin, Spread)> {
    Origin::ALL
        .iter()
        .filter_map(|&o| {
            let v: Vec<f32> = samples
                .iter()
                .filter(|s| s.negative == negative && s.origin == o)
                .map(|s| s.relevance)
                .collect();
            spread(&v).map(|sp| (o, sp))
        })
        .collect()
}
