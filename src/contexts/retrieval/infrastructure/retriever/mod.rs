mod builder;
mod pipeline;
mod search_index;
#[cfg(test)]
mod tests;

pub use builder::RetrieverBuilder;
pub use pipeline::MAX_RESULTS;
pub(in crate::contexts::retrieval) use search_index::measured;

use crate::contexts::embedding::Embedder;
use crate::contexts::projects::MemoryFilter;
use crate::contexts::retrieval::budget::admission;
use crate::contexts::retrieval::domain::ranking::boosted;
use crate::contexts::retrieval::domain::ranking::Ranking;
use crate::contexts::retrieval::domain::search_report::{
    summarize, Boost, Explain, HitSummary, StageReport, StageTrace,
};
use crate::contexts::retrieval::rare::RareTerms;
use crate::contexts::retrieval::rerank::Reranking;
use crate::shared::domain::config::Profile;
use crate::shared::domain::hit::Hit;
use crate::shared::domain::scores::Relevance;
use crate::shared::infrastructure::pack::scope::RowSet;
use crate::shared::infrastructure::pack::Pack;
use crate::shared::infrastructure::store::IndexReader;
use anyhow::Result;
use pipeline::Pipeline;
use search_index::{MemoryIndex, MountedIndex};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

pub struct Retriever {
    ranking: Ranking,
    /// `None` when a pack answers every stage the caller's profile can reach
    /// (see `Retriever::packed`). Only graph expansion still reads it per
    /// query, and only when the pack has no `pack.graph`; link counts and
    /// lifecycles are read from it once, when the retriever is built.
    store: Option<IndexReader>,
    embedder: Box<dyn Embedder>,
    /// Present when a pack was published beside the index. Absent for an
    /// index built before packs existed, in which case every query is refused
    /// — see `Pipeline::start`.
    pack: Option<Arc<Pack>>,
    memory: Option<Arc<Pack>>,
    memory_unavailable: Option<String>,
    scope: Option<RowSet>,
    memory_filter: Option<MemoryFilter>,
    mounts: Vec<(String, Arc<Pack>)>,
    follow_entities: bool,
    match_entities: bool,
    reranking: Option<Reranking>,
}

impl Retriever {
    /// Weight `relevance` ITSELF and order by it — the single definition of
    /// how a hit's worth is decided, used by every path that can return.
    ///
    /// Every return in `run` must go through this before it gates or traces.
    /// The pre-fusion deadline path did neither: it returned raw `vector_hits`,
    /// so a transcript at cosine 0.78 cleared the hook's 0.70 gate on that path
    /// while its effective relevance was 0.78 x 0.45 = 0.35 and every other
    /// path cut it — the exact defect the long note at the fusion path's call
    /// site records as fixed, reachable again whenever tier 1 overran its
    /// budget. It also handed the dashboard an unweighted pool to draw a
    /// weighted gate line across.
    pub(in crate::contexts::retrieval) fn weight_and_order(
        &self,
        hits: &mut [Hit],
        rare: &RareTerms,
    ) -> Vec<Boost> {
        let boosts = self.boost_rare_words(hits, rare);
        self.ranking.weight_and_order(hits);
        boosts
    }

    fn boost_rare_words(&self, hits: &mut [Hit], rare: &RareTerms) -> Vec<Boost> {
        let strength = self.ranking.weights.rare_word;
        if rare.is_empty() || strength <= 0.0 {
            return Vec::new();
        }
        let words = rare.words_to_check();
        let main = self.pack.as_deref();
        let mut containment: Vec<(&Pack, HashMap<&str, Vec<usize>>)> = Vec::new();
        let mut boosts = Vec::new();
        for h in hits.iter_mut().filter(|h| h.relevance.is_measured()) {
            let Some(pack) = self.pack_holding(h) else {
                continue;
            };
            let Some(row) = pack.row_of(&h.chunk_id) else {
                continue;
            };
            let at = match containment.iter().position(|(p, _)| std::ptr::eq(*p, pack)) {
                Some(at) => at,
                None => {
                    let rows = words.iter().map(|t| (*t, pack.rows_with_term(t))).collect();
                    containment.push((pack, rows));
                    containment.len() - 1
                }
            };
            let rows = &containment[at].1;
            let mentioning_row = main.is_some_and(|m| std::ptr::eq(m, pack)).then_some(row);
            let share = rare.share_with(
                |t| rows.get(t).is_some_and(|r| r.binary_search(&row).is_ok()),
                mentioning_row,
            );
            if share > 0.0 {
                let unboosted = h.relevance.value();
                h.relevance = Relevance::new(boosted(unboosted, strength, share));
                boosts.push(Boost {
                    chunk_id: h.chunk_id.clone(),
                    unboosted,
                    boosted: h.relevance.value(),
                    share,
                });
            }
        }
        boosts
    }

    fn pack_holding(&self, hit: &Hit) -> Option<&Pack> {
        if hit.memory.is_some() {
            return self.memory.as_deref();
        }
        match &hit.mount {
            Some(name) => self
                .mounts
                .iter()
                .find(|(mounted, _)| mounted == name)
                .map(|(_, pack)| pack.as_ref()),
            None => self.pack.as_deref(),
        }
    }

    /// Weight, record the pre-gate pool, then gate — the three steps every
    /// return in `run` owes its caller, in the one order that is correct.
    ///
    /// They are inseparable, so they live in one place. Weighting must precede
    /// the gate or the threshold reads a raw cosine; the trace must sit between
    /// them or the dashboard loses the hits the gate cut. Three shipped defects
    /// came from an exit path performing some of this and forgetting the rest —
    /// one forgot to weight, two forgot to trace — and each fix taught only the
    /// path in front of it. A fourth exit added later cannot repeat that: there
    /// is nothing left at the call site to forget.
    pub(super) fn weight_trace_and_gate(
        &self,
        hits: &mut Vec<Hit>,
        rare: &RareTerms,
        min_relevance: f32,
        trace: Option<&mut Vec<StageTrace>>,
    ) -> Vec<Boost> {
        let boosts = self.weight_and_order(hits, rare);
        if let Some(t) = trace {
            t.push(StageTrace {
                name: "fused",
                hits: hits.iter().map(summarize).collect(),
            });
        }
        hits.retain(|h| h.relevance.clears(min_relevance));
        boosts
    }

    pub fn search(&self, query: &str, p: &Profile) -> Result<Vec<Hit>> {
        Ok(self.run(query, p, 0.0, None)?.0)
    }

    /// Search, discarding anything below `min_relevance` BEFORE diversity
    /// selection runs.
    ///
    /// Callers that gate their own results must use this. Gating afterwards let
    /// MMR spend its slots on hits the caller was about to throw away, so a
    /// perfectly good match sitting just outside the diversity cut was lost for
    /// a reason that had nothing to do with how relevant it was.
    pub fn search_gated(&self, query: &str, p: &Profile, min_relevance: f32) -> Result<Vec<Hit>> {
        Ok(self.run(query, p, min_relevance, None)?.0)
    }

    /// `search_gated`, plus the stage report — so a caller can gate correctly
    /// AND tell whether the pipeline ran what the profile asked for.
    ///
    /// The hook needs both. Gating after the fact instead would undo the
    /// reason `search_gated` exists: the gate belongs before rerank and
    /// diversity, or MMR spends its slots on hits the caller will discard.
    pub fn search_gated_with_report(
        &self,
        query: &str,
        p: &Profile,
        min_relevance: f32,
    ) -> Result<(Vec<Hit>, StageReport)> {
        self.run(query, p, min_relevance, None)
    }

    pub fn search_with_report(&self, query: &str, p: &Profile) -> Result<(Vec<Hit>, StageReport)> {
        self.run(query, p, 0.0, None)
    }

    /// Search with the pipeline made visible. The collector costs nothing on
    /// the hook path — every existing caller passes `None`.
    ///
    /// Gates with `threshold` as `min_relevance`, exactly like `search_gated`
    /// does — see that method's doc comment. An earlier version passed 0.0
    /// here so the pipeline filtered nothing, then computed `injected` as a
    /// post-hoc filter over the UNGATED, post-MMR result. That let diversity
    /// selection spend a slot on a sub-threshold chunk and evict one that had
    /// actually cleared the bar, so `injected` no longer matched what
    /// `search_gated` — what the hook actually injects — would return. The
    /// pre-gate pool the dashboard wants to SHOW (so it can draw the hits the
    /// gate cut) is captured separately, as the `"fused"` stage recorded
    /// inside `run`, immediately before the gate is applied.
    ///
    /// `max_tokens` is the surface's injection budget, and it is what makes
    /// `injected` honest. Clearing the gate is not the same as being injected:
    /// `context::build_context` stops once the budget is spent, so ten gated
    /// chunks are commonly three or four injected ones. `injected` is
    /// therefore the budget-admitted PREFIX of `fused`, counted by the same
    /// `hook::fit_to_budget` the hook renders with — the arithmetic exists
    /// once, so the column and the prompt cannot disagree. Everything the gate
    /// let through stays in `fused` (and the `"fused"` stage), so a chunk the
    /// budget dropped is still visible; it is simply not marked as injected.
    pub fn search_explained(
        &self,
        query: &str,
        p: &Profile,
        threshold: f32,
        max_tokens: usize,
    ) -> Result<Explain> {
        let t0 = Instant::now();
        let mut stages = Vec::new();
        let (hits, report) = self.run(query, p, threshold, Some(&mut stages))?;
        let fused: Vec<HitSummary> = hits.iter().map(summarize).collect();
        // `hits` is already gated at `threshold`, so it is exactly what
        // `search_gated` returns — i.e. exactly what the hook hands to
        // `build_context`. What that call would actually fit in the prompt is
        // the leading `admitted` of them.
        let admitted = admission(&hits, max_tokens);
        let injected: Vec<String> = fused
            .iter()
            .take(admitted.count)
            .map(|h| h.chunk_id.clone())
            .collect();
        let cut = injected.last().filter(|_| admitted.last_is_cut).cloned();
        Ok(Explain {
            stages,
            fused,
            threshold: report.reranked_gate.unwrap_or(threshold),
            injected,
            cut,
            degraded: report.degraded,
            bm25_unavailable: None,
            vectors_unavailable: report.vectors_unavailable,
            memory_unavailable: report.memory_unavailable,
            rerank_unavailable: report.rerank_unavailable,
            rare_terms: report.rare_terms,
            boosts: report.boosts,
            entities: report.entities,
            elapsed_ms: t0.elapsed().as_millis(),
        })
    }

    fn run(
        &self,
        query: &str,
        p: &Profile,
        min_relevance: f32,
        trace: Option<&mut Vec<StageTrace>>,
    ) -> Result<(Vec<Hit>, StageReport)> {
        Pipeline::start(self, query, p, min_relevance, trace)?.execute()
    }

    fn memory_index(&self) -> Option<MemoryIndex<'_>> {
        self.memory.as_deref().map(|pack| MemoryIndex {
            pack,
            filter: self.memory_filter.as_ref(),
            min_confidence: self.ranking.memory.min_confidence,
        })
    }

    fn mounted_indexes(&self) -> impl Iterator<Item = MountedIndex<'_>> {
        self.mounts
            .iter()
            .map(|(name, pack)| MountedIndex { name, pack })
    }

    pub fn scope(&self) -> Option<&RowSet> {
        self.scope.as_ref()
    }

    /// `None` for a storeless, pack-only retriever (see `Retriever::packed`).
    pub fn store(&self) -> Option<&IndexReader> {
        self.store.as_ref()
    }

    pub fn pack(&self) -> Option<&Pack> {
        self.pack.as_deref()
    }
}

pub(crate) fn needs_query_embed(
    main_has_vectors: Option<bool>,
    memory_has_vectors: Option<bool>,
) -> bool {
    match main_has_vectors {
        None | Some(true) => true,
        Some(false) => memory_has_vectors == Some(true),
    }
}
