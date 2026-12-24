use super::lifecycle::Lifecycle;
use super::memory_facts::MemoryFacts;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub struct Hit {
    pub chunk_id: String,
    pub doc_id: String,
    pub text: String,
    pub heading_path: String,
    pub uri: String,
    pub title: String,
    pub page_no: Option<i64>,
    /// Fused rank value. Drives ORDER. Not comparable across pipelines: RRF sums
    /// land in ~0.015-0.049, a reranked hit is exactly 1.0 or 0.0.
    pub score: f32,
    /// Semantic similarity in [0,1]. Drives the injection GATE.
    ///
    /// `score` cannot serve this purpose: RRF's maximum is about 0.049, so any
    /// human-meaningful threshold (0.55, 0.4) rejects every hit and the prompt
    /// hook silently injects nothing, forever, with no error. Vector search sets
    /// this from the cosine similarity it already computes; BM25 and graph
    /// expansion have no similarity of their own and set 0.0; fusion keeps the
    /// MAX across merged duplicates; the reranker overwrites it with its verdict.
    pub relevance: f32,
    /// Which loader produced the document: `markdown`, `pdf`, `web`,
    /// `transcript`. Retrieval treats these differently — see `source_weight`.
    pub source_type: String,
    /// How many documents link to this hit's document, carried from the pack
    /// row this hit was hydrated from (`pack.links`, joined by row ordinal).
    ///
    /// It is 0 on every hit the STORE produced, and deliberately so: the store
    /// path already holds the whole `inbound_link_counts` map, which also
    /// covers graph-expanded hits that have no pack row at all. `rank_weight`
    /// reads exactly one of the two sources, never a mixture — see
    /// `retrieve::Authority`.
    ///
    /// Not a ranking signal on its own. It is `authority_lift`'s numerator,
    /// and `authority_lift` returns exactly 1.0 whenever authority is off, so
    /// a populated `inbound` changes nothing until `[weights] authority` is.
    pub inbound: u32,
    /// This row's document lifecycle. Filled by `Pack::hydrate` from
    /// `pack.status` using the row ordinal, exactly as `inbound` is filled from
    /// `pack.links`. `Current` on any `Hit` that did not come through hydrate —
    /// including every write-path `Hit` — which is the no-op value.
    pub lifecycle: Lifecycle,
    pub last_used: Option<i64>,
    pub memory: Option<MemoryFacts>,
    pub mount: Option<String>,
    pub superseded_by: Option<Successor>,
}

impl Hit {
    pub fn is_superseded(&self) -> bool {
        self.superseded_by.is_some() || self.lifecycle == Lifecycle::Superseded
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Successor {
    pub title: String,
    pub uri: String,
}
