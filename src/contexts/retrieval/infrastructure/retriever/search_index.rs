use crate::contexts::memory::meets_confidence_floor;
use crate::contexts::projects::MemoryFilter;
use crate::shared::domain::config::Profile;
use crate::shared::domain::hit::Hit;
use crate::shared::domain::scores::{FusionScore, Relevance};
use crate::shared::infrastructure::pack::records::Record;
use crate::shared::infrastructure::pack::scope::RowSet;
use crate::shared::infrastructure::pack::Pack;
use anyhow::Result;
use std::collections::HashMap;

pub(super) trait SearchIndex {
    fn pack(&self) -> &Pack;

    fn scope(&self) -> Option<&RowSet> {
        None
    }

    fn admit(&self, hit: Hit) -> Option<Hit> {
        Some(hit)
    }

    fn may_hold(&self, _hit: &Hit) -> bool {
        true
    }

    fn nearest(&self, query: &[f32], p: &Profile) -> Result<Vec<Hit>> {
        Ok(self
            .pack()
            .search_in(query, p.candidates_k, p.efs, self.scope())?
            .into_iter()
            .filter_map(|(r, similarity)| self.admit(measured(r, similarity)))
            .collect())
    }

    fn matching(&self, query: &str, p: &Profile) -> Result<Vec<Hit>> {
        Ok(self
            .pack()
            .bm25_in(query, p.candidates_k, self.scope())?
            .into_iter()
            .filter_map(|(r, bm25)| self.admit(unmeasured(r, bm25)))
            .collect())
    }

    fn similarity_to(&self, query: &[f32], chunk_ids: &[String]) -> Result<HashMap<String, f32>> {
        self.pack().cosine_for(query, chunk_ids)
    }
}

#[derive(Clone, Copy)]
pub(super) struct MainIndex<'a> {
    pub pack: &'a Pack,
    pub scope: Option<&'a RowSet>,
}

impl SearchIndex for MainIndex<'_> {
    fn pack(&self) -> &Pack {
        self.pack
    }

    fn scope(&self) -> Option<&RowSet> {
        self.scope
    }
}

pub(super) struct MemoryIndex<'a> {
    pub pack: &'a Pack,
    pub filter: Option<&'a MemoryFilter>,
    pub min_confidence: u8,
}

impl SearchIndex for MemoryIndex<'_> {
    fn pack(&self) -> &Pack {
        self.pack
    }

    fn admit(&self, hit: Hit) -> Option<Hit> {
        let Some(m) = &hit.memory else {
            return self.filter.is_none_or(|f| f.admits(None)).then_some(hit);
        };
        let admitted = self.filter.is_none_or(|f| f.admits(m.project.as_deref()))
            && meets_confidence_floor(m.origin, m.confidence, self.min_confidence);
        admitted.then_some(hit)
    }
}

pub(super) struct MountedIndex<'a> {
    pub name: &'a str,
    pub pack: &'a Pack,
}

impl SearchIndex for MountedIndex<'_> {
    fn pack(&self) -> &Pack {
        self.pack
    }

    fn admit(&self, hit: Hit) -> Option<Hit> {
        Some(Hit {
            mount: Some(self.name.to_string()),
            memory: None,
            ..hit
        })
    }

    fn may_hold(&self, hit: &Hit) -> bool {
        hit.mount.is_some()
    }
}

pub(in crate::contexts::retrieval) fn measured(r: Record, similarity: f32) -> Hit {
    Hit {
        relevance: Relevance::new(similarity),
        ..unmeasured(r, similarity)
    }
}

/// A BM25 score, an entity match and a graph edge are ordinal: they can only
/// ever be `score`. `Relevance::UNMEASURED` means "never measured", and the
/// measure stage is the only thing allowed to replace it with a real cosine.
/// See `Pack::bm25`'s doc comment for why conflating the two shipped a defect
/// class of its own.
pub(super) fn unmeasured(r: Record, rank_value: f32) -> Hit {
    Hit {
        chunk_id: r.chunk_id,
        doc_id: r.doc_id,
        text: r.text,
        heading_path: r.heading_path,
        uri: r.uri,
        title: r.title,
        page_no: r.page_no,
        score: FusionScore::new(rank_value),
        relevance: Relevance::UNMEASURED,
        source_type: r.source_type,
        inbound: r.inbound,
        lifecycle: r.lifecycle,
        last_used: r.last_used,
        memory: r.memory,
        mount: None,
        superseded_by: r.superseded_by,
    }
}
