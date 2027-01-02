use super::search_index::{unmeasured, MainIndex, MemoryIndex, MountedIndex, SearchIndex};
use super::{needs_query_embed, Retriever};
use crate::contexts::corpus::entities::match_entities;
use crate::contexts::embedding::EmbedUnavailable;
use crate::contexts::retrieval::domain::candidates::worth_reranking;
use crate::contexts::retrieval::domain::search_report::{summarize, StageReport, StageTrace};
use crate::contexts::retrieval::fusion;
use crate::contexts::retrieval::rare::RareTerms;
use crate::shared::domain::config::{GraphExpansion, Profile};
use crate::shared::domain::hit::Hit;
use crate::shared::domain::scores::Relevance;
use crate::shared::infrastructure::pack::{Pack, PackRefused};
use anyhow::Result;
use std::time::{Duration, Instant};

/// How much a graph neighbour counts against a direct match in fusion.
const GRAPH_WEIGHT: f32 = 0.2;

const DIRECT_WEIGHT: f32 = 1.0;

const GRAPH_SEEDS: usize = 5;

pub const MAX_RESULTS: usize = 10;

type RankedLists = Vec<(f32, Vec<Hit>)>;

pub(super) struct Pipeline<'a> {
    retriever: &'a Retriever,
    query: &'a str,
    profile: &'a Profile,
    min_relevance: f32,
    trace: Option<&'a mut Vec<StageTrace>>,
    started: Instant,
    report: StageReport,
    main: MainIndex<'a>,
    memory: Option<MemoryIndex<'a>>,
    mounts: Vec<MountedIndex<'a>>,
    named_entities: Vec<u32>,
    rare: RareTerms,
    query_vector: Vec<f32>,
    keyword_order: Vec<String>,
}

struct VectorHits {
    all: Vec<Hit>,
    graph_seeds: Vec<String>,
}

impl<'a> Pipeline<'a> {
    pub fn start(
        retriever: &'a Retriever,
        query: &'a str,
        profile: &'a Profile,
        min_relevance: f32,
        trace: Option<&'a mut Vec<StageTrace>>,
    ) -> Result<Self> {
        let started = Instant::now();
        let Some(pack) = retriever.pack.as_deref() else {
            return Err(PackRefused(anyhow::anyhow!(
                "this index predates the retrieval pack and can no longer be searched \
                 directly — run `rhebok index --compact` to rebuild the pack from the rows \
                 you already have (no re-embedding), or `rhebok index --reindex` to rebuild \
                 from source"
            ))
            .into());
        };
        let named_entities = if retriever.match_entities {
            match_entities(pack, query)
        } else {
            Vec::new()
        };
        let rare = if retriever.ranking.weights.rare_word > 0.0 {
            RareTerms::from_query_with_entities(pack, query, &named_entities)
        } else {
            RareTerms::none()
        };
        let query_vector = embed_if_any_pack_has_vectors(retriever, pack, query)?;
        let report = StageReport {
            entities: named_entities
                .iter()
                .filter_map(|&e| pack.entities()?.name(e).map(str::to_string))
                .collect(),
            rare_terms: rare.terms().to_vec(),
            query_vector: query_vector.clone(),
            memory_unavailable: retriever.memory_unavailable.clone(),
            ..StageReport::default()
        };
        Ok(Self {
            retriever,
            query,
            profile,
            min_relevance,
            trace,
            started,
            report,
            main: MainIndex {
                pack,
                scope: retriever.scope.as_ref(),
            },
            memory: retriever.memory_index(),
            mounts: retriever.mounted_indexes().collect(),
            named_entities,
            rare,
            query_vector,
            keyword_order: Vec::new(),
        })
    }

    pub fn execute(mut self) -> Result<(Vec<Hit>, StageReport)> {
        let vector = self.find_by_vector()?;
        if !self.asks_for_more_than_vectors() || self.out_of_time() {
            return Ok(self.settle_for(vector.all));
        }
        // Weights, not a bare list: see `rrf_weighted`. Vector and keyword are
        // direct evidence about THIS query; graph expansion is evidence about
        // what a document is connected to.
        let mut lists = vec![(DIRECT_WEIGHT, vector.all.clone())];
        self.find_by_keyword(&mut lists)?;
        self.find_by_entity(&mut lists)?;
        self.expand_through_links(&vector.graph_seeds, &mut lists)?;
        // Guarded like every other optional stage. It used to run unconditionally,
        // so a run that had already blown its budget still paid for fusion, the
        // cosine backfill and diversity before returning. Vector hits are the
        // honest fallback: they are the only list that always exists.
        if self.out_of_time() {
            return Ok(self.settle_for(vector.all));
        }
        let mut fused = self.fuse(lists);
        self.measure_what_vectors_missed(&mut fused);
        let mut fused = self.rerank(fused);
        self.weight_and_gate(&mut fused);
        Ok(self.diversify(fused))
    }

    /// Both paths set `relevance` from a real cosine, which is the only
    /// signal the gate may read. Nothing else but the measure stage may write it.
    fn find_by_vector(&mut self) -> Result<VectorHits> {
        let qv = &self.query_vector;
        let mut all = self.main.nearest(qv, self.profile)?;
        let graph_seeds = all
            .iter()
            .take(GRAPH_SEEDS)
            .map(|h| h.chunk_id.clone())
            .collect();
        if let Some(memory) = &self.memory {
            all.extend(memory.nearest(qv, self.profile)?);
            most_relevant_first(&mut all);
            self.report.stages_run.push("memory");
        }
        for mount in &self.mounts {
            all.extend(mount.nearest(qv, self.profile)?);
        }
        if !self.mounts.is_empty() {
            most_relevant_first(&mut all);
            self.report.stages_run.push("mounts");
        }
        // A pack with no vectors (phase 1 of an asynchronous index, see
        // `Manifest::rows_with_vectors`) answers `pk.search` with an honest
        // empty list rather than an error — see `Pack::search`'s doc comment
        // — so nothing above would otherwise say why the vector stage came up
        // empty. This
        // must not look like an honest no-match to a caller reading stderr.
        if !self.main.pack.has_vectors() {
            self.report.vectors_unavailable =
                Some("pack has no vectors yet (phase 1 of an asynchronous index)".to_string());
        }
        self.report.stages_run.push("vector");
        self.show("vector", &all);
        Ok(VectorHits { all, graph_seeds })
    }

    /// Tier 0 asks for nothing past vector search (no bm25, no graph, no
    /// rerank). Running fusion/mmr anyway would be a no-op on quality but NOT
    /// on `stages_run` — and relying on the *deadline* to skip them instead
    /// is a race: measured, it passed alone and failed under load in the
    /// same process (tier 0's 90ms budget sits right at the ~65-90ms warm
    /// floor). Gate on what the profile asked for, not on how fast the
    /// machine happened to be this run; the deadline check below still
    /// covers the "asked for more but ran out of time" case genuinely.
    fn asks_for_more_than_vectors(&self) -> bool {
        let p = self.profile;
        p.bm25 || p.graph.is_some() || p.rerank.is_some() || !self.named_entities.is_empty()
    }

    fn find_by_keyword(&mut self, lists: &mut RankedLists) -> Result<()> {
        if !self.profile.bm25 {
            return Ok(());
        }
        let first = lists.len();
        lists.push((DIRECT_WEIGHT, self.main.matching(self.query, self.profile)?));
        self.report.stages_run.push("bm25");
        let mounts = self.mounts.iter().map(|m| m as &dyn SearchIndex);
        let memory = self.memory.iter().map(|m| m as &dyn SearchIndex);
        for index in mounts.chain(memory) {
            let found = index.matching(self.query, self.profile)?;
            if !found.is_empty() {
                lists.push((DIRECT_WEIGHT, found));
            }
        }
        self.keyword_order = lists[first..]
            .iter()
            .flat_map(|(_, found)| found)
            .map(|h| h.chunk_id.clone())
            .collect();
        self.show("bm25", lists[first..].iter().flat_map(|(_, found)| found));
        Ok(())
    }

    fn find_by_entity(&mut self, lists: &mut RankedLists) -> Result<()> {
        if self.named_entities.is_empty() || self.out_of_time() {
            return Ok(());
        }
        let mentioning: Vec<Hit> = self
            .main
            .pack
            .rows_mentioning(
                &self.named_entities,
                &self.query_vector,
                self.profile.candidates_k,
                self.main.scope,
            )?
            .into_iter()
            .map(|(r, similarity)| unmeasured(r, similarity))
            .collect();
        if !mentioning.is_empty() {
            self.show("entities", &mentioning);
            lists.push((DIRECT_WEIGHT, mentioning));
            self.report.stages_run.push("entities");
        }
        Ok(())
    }

    fn expand_through_links(&mut self, seeds: &[String], lists: &mut RankedLists) -> Result<()> {
        let Some(graph) = self.profile.graph else {
            return Ok(());
        };
        if self.out_of_time() {
            return Ok(());
        }
        let pack = self.main.pack;
        let mut expanded = self.neighbours_of(seeds, graph)?;
        if let Some(scope) = self.main.scope {
            expanded.retain(|h| pack.row_of(&h.chunk_id).is_some_and(|r| scope.contains(r)));
        }
        if self.retriever.ranking.weights.decay.enabled {
            for h in &mut expanded {
                h.last_used = pack.last_used_of(&h.chunk_id);
            }
        }
        self.report.stages_run.push("graph");
        self.show("graph", &expanded);
        lists.push((GRAPH_WEIGHT, expanded));
        Ok(())
    }

    fn neighbours_of(&self, seeds: &[String], graph: GraphExpansion) -> Result<Vec<Hit>> {
        let pack = self.main.pack;
        if pack.has_graph() {
            return Ok(pack
                .expand(
                    seeds,
                    graph.hops,
                    graph.max_neighbors,
                    self.retriever.follow_entities,
                )?
                .into_iter()
                .map(|r| unmeasured(r, 0.0))
                .collect());
        }
        let store = self.retriever.store.as_ref().ok_or_else(|| {
            anyhow::anyhow!(
                "tier \"{}\" requires graph expansion, but the pack has no \
                 pack.graph and this retriever has no store; run \
                 `rhebok index --compact` to republish the pack",
                self.profile.name
            )
        })?;
        store.expand(seeds, graph.hops, graph.max_neighbors)
    }

    /// Rank-based, so mixed score scales need no normalizing.
    fn fuse(&mut self, lists: RankedLists) -> Vec<Hit> {
        let fused = fusion::rrf_weighted(lists, 60.0);
        self.report.stages_run.push("fusion");
        fused
    }

    /// Measure similarity for hits that never had one.
    ///
    /// BM25 and graph expansion match on words and on edges, so their hits
    /// arrive with `Relevance::UNMEASURED` — "never measured", not "dissimilar".
    /// Since the gate reads relevance, a keyword-only hit could not clear any
    /// positive threshold at any tier, and at the fast tier (the prompt hook,
    /// no reranker) nothing downstream could ever restore it. Backfilling the
    /// real cosine costs one indexed lookup over the handful of hits that
    /// vector search did not already return.
    ///
    /// Same `(1 + s) / 2` scale as vector search — see `Pack::cosine_for`'s
    /// doc comment and `pack_vector_search_and_pack_measure_agree_on_the_same_chunk`.
    fn measure_what_vectors_missed(&mut self, fused: &mut [Hit]) {
        if fused.iter().any(|h| !h.relevance.is_measured()) {
            self.report.stages_run.push("measure");
        }
        let mounts = self.mounts.iter().map(|m| m as &dyn SearchIndex);
        let memory = self.memory.iter().map(|m| m as &dyn SearchIndex);
        for index in std::iter::once(&self.main as &dyn SearchIndex)
            .chain(mounts)
            .chain(memory)
        {
            let unmeasured: Vec<String> = fused
                .iter()
                .filter(|h| !h.relevance.is_measured() && index.may_hold(h))
                .map(|h| h.chunk_id.clone())
                .collect();
            if unmeasured.is_empty() {
                continue;
            }
            let Ok(similarity) = index.similarity_to(&self.query_vector, &unmeasured) else {
                continue;
            };
            for h in fused.iter_mut() {
                if let Some(s) = similarity.get(&h.chunk_id) {
                    h.relevance = Relevance::new(*s);
                }
            }
        }
    }

    // Fusion decides WHICH candidates. The cosine decides their ORDER.
    //
    // RRF is ordinal: it knows a chunk placed third, not that it placed
    // third by a hair or by a mile. `relevance` is a real [0,1] similarity,
    // and once the measure stage above has one for every hit it is strictly
    // more informative than the rank sum. Measured over a 10-case golden
    // set, ordering by cosine instead of by RRF:
    //
    //     tier          RRF    cosine
    //     fast         0.80      0.90
    //     balanced     0.80      1.00
    //     thorough     0.80      1.00
    //     exhaustive   0.60      1.00
    //
    // BM25 and graph expansion still earn their place — they decide what
    // reaches this point, which is recall. It is their RANK contribution
    // that was hurting precision.
    //
    // Weight relevance ITSELF, so the gate and the ordering agree.
    //
    // An earlier version weighted only the sort key, leaving `relevance`
    // raw so the threshold kept its calibrated meaning. That made the two
    // signals contradict each other: ordering had decided a transcript was
    // worth less, while the gate still read its unweighted cosine and let
    // it in at full strength. Measured on one query — ten hits
    // cleared 0.70 and six were transcripts, every one of them injected.
    //
    // `relevance` is therefore the EFFECTIVE relevance of a hit: how
    // similar it is, discounted by how authoritative its source is. The
    // threshold is calibrated against that, and `rhebok bench` measures it.
    // Gating happens here too, BEFORE rerank and diversity, so neither
    // spends its budget or its slots on hits the caller has already decided
    // it will not use.
    fn weight_and_gate(&mut self, hits: &mut Vec<Hit>) {
        self.report.boosts = self.retriever.weight_trace_and_gate(
            hits,
            &self.rare,
            self.min_relevance,
            self.trace.as_deref_mut(),
        );
    }

    fn rerank(&mut self, hits: Vec<Hit>) -> Vec<Hit> {
        let (Some(stage), Some(reranking)) = (&self.profile.rerank, &self.retriever.reranking)
        else {
            return hits;
        };
        if hits.is_empty() {
            return hits;
        }
        let mut pool = worth_reranking(hits.clone(), &self.keyword_order, stage.candidates);
        let allowed = Duration::from_millis(stage.timeout_ms.into());
        match reranking.blend_into(self.query, &mut pool, allowed) {
            Ok(()) => {
                self.report.stages_run.push("rerank");
                if self.min_relevance > 0.0 {
                    self.min_relevance = reranking.gate;
                    self.report.reranked_gate = Some(reranking.gate);
                }
                pool
            }
            Err(why) => {
                self.report.rerank_unavailable = Some(format!("{why:#}"));
                hits
            }
        }
    }

    /// Guarded like every other optional stage: MMR is O(n*k) similarity
    /// comparisons over the candidate set, which is not free at tier 4.
    /// Truncating in rank order is the correct degradation — it keeps the
    /// best hits and only gives up the variety pass.
    fn diversify(mut self, hits: Vec<Hit>) -> (Vec<Hit>, StageReport) {
        if self.out_of_time() {
            return self.finish(hits);
        }
        let varied = fusion::mmr(hits, self.profile.mmr_lambda, MAX_RESULTS);
        self.report.stages_run.push("mmr");
        self.finish(varied)
    }

    fn settle_for(mut self, mut hits: Vec<Hit>) -> (Vec<Hit>, StageReport) {
        self.weight_and_gate(&mut hits);
        self.finish(hits)
    }

    fn finish(mut self, mut hits: Vec<Hit>) -> (Vec<Hit>, StageReport) {
        hits.truncate(MAX_RESULTS);
        self.report.elapsed_ms = self.elapsed_ms();
        (hits, self.report)
    }

    fn elapsed_ms(&self) -> u128 {
        self.started.elapsed().as_millis()
    }

    fn out_of_time(&mut self) -> bool {
        let over = self.profile.time_left_ms(self.elapsed_ms()) == Some(0);
        self.report.degraded |= over;
        over
    }

    fn show<'h>(&mut self, name: &'static str, hits: impl IntoIterator<Item = &'h Hit>) {
        if let Some(trace) = self.trace.as_deref_mut() {
            trace.push(StageTrace {
                name,
                hits: hits.into_iter().map(summarize).collect(),
            });
        }
    }
}

/// Tagged `EmbedUnavailable`: this is the ONE call in the pipeline that talks
/// to Ollama, so it is the only failure a caller may report as an embedding
/// outage. Everything else that can fail is the store.
fn embed_if_any_pack_has_vectors(r: &Retriever, main: &Pack, query: &str) -> Result<Vec<f32>> {
    let needed = needs_query_embed(
        Some(main.has_vectors()),
        r.memory.as_ref().map(|m| m.has_vectors()),
    );
    if !needed {
        return Ok(Vec::new());
    }
    Ok(r.embedder.embed_query(query).map_err(EmbedUnavailable)?)
}

fn most_relevant_first(hits: &mut [Hit]) {
    hits.sort_by(|a, b| {
        a.relevance
            .strongest_first(b.relevance)
            .then_with(|| a.chunk_id.cmp(&b.chunk_id))
    });
}
