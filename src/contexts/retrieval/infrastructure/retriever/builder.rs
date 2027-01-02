use super::Retriever;
use crate::contexts::embedding::Embedder;
use crate::contexts::projects::MemoryFilter;
use crate::contexts::retrieval::domain::ranking::{Authority, LifecycleSource, Ranking};
use crate::contexts::retrieval::rerank::Reranking;
use crate::shared::domain::config::{Config, MemoryConfig, Weights};
use crate::shared::infrastructure::clock::now_secs;
use crate::shared::infrastructure::pack::scope::{self, RowSet, ScopeError};
use crate::shared::infrastructure::pack::Pack;
use crate::shared::infrastructure::store::IndexReader;
use anyhow::Result;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct RetrieverBuilder {
    store: Option<IndexReader>,
    embedder: Box<dyn Embedder>,
    pack: Option<Arc<Pack>>,
    weights: Weights,
    memory: Option<Arc<Pack>>,
    memory_cfg: MemoryConfig,
    memory_unavailable: Option<String>,
    scope: Option<WantedScope>,
    excluded_rows: BTreeSet<usize>,
    memory_filter: Option<MemoryFilter>,
    mounts: Vec<(String, Arc<Pack>)>,
    follow_entities: bool,
    match_entities: bool,
    reranking: Option<Reranking>,
}

struct WantedScope {
    dir: PathBuf,
    wanted: Vec<(String, String)>,
}

impl Retriever {
    pub fn from_store(
        store: impl Into<IndexReader>,
        embedder: Box<dyn Embedder>,
    ) -> RetrieverBuilder {
        RetrieverBuilder::new(Some(store.into()), None, embedder)
    }

    /// A retriever backed by `pack` alone — no store is ever opened.
    ///
    /// Only correct for a caller whose profile never sets `graph`: expansion
    /// still requires the store, and `search`/`search_gated`/etc. return a
    /// clear error rather than a panic or a silent empty result when a profile
    /// asks for it anyway. See `open_retriever` for the decision of
    /// which case applies.
    ///
    /// Authority weighting used to be the second disqualifier and no longer
    /// is: `pack.links` carries the inbound counts, so `build` picks
    /// `Authority::Pack` here and the lift runs with no database open.
    pub fn packed(pack: impl Into<Arc<Pack>>, embedder: Box<dyn Embedder>) -> RetrieverBuilder {
        RetrieverBuilder::new(None, Some(pack.into()), embedder)
    }
}

impl RetrieverBuilder {
    fn new(
        store: Option<IndexReader>,
        pack: Option<Arc<Pack>>,
        embedder: Box<dyn Embedder>,
    ) -> Self {
        Self {
            store,
            embedder,
            pack,
            weights: Config::default().weights,
            memory: None,
            memory_cfg: MemoryConfig::default(),
            memory_unavailable: None,
            scope: None,
            excluded_rows: BTreeSet::new(),
            memory_filter: None,
            mounts: Vec::new(),
            follow_entities: false,
            match_entities: false,
            reranking: None,
        }
    }

    /// Order results with these per-source-type weights instead of the defaults.
    pub fn with_weights(mut self, weights: Weights) -> Self {
        self.weights = weights;
        self
    }

    /// Read hits from `pack` instead of the store.
    pub fn with_pack<P: Into<Arc<Pack>>>(mut self, pack: Option<P>) -> Self {
        self.pack = pack.map(Into::into);
        self
    }

    pub fn with_scope(mut self, dir: &Path, wanted: &[(String, String)]) -> Self {
        self.scope = (!wanted.is_empty()).then(|| WantedScope {
            dir: dir.to_path_buf(),
            wanted: wanted.to_vec(),
        });
        self
    }

    pub fn excluding_rows(mut self, rows: &BTreeSet<usize>) -> Self {
        self.excluded_rows.extend(rows);
        self
    }

    pub fn with_mounts(mut self, mounts: Vec<(String, Arc<Pack>)>) -> Self {
        self.mounts = mounts;
        self
    }

    pub fn with_entity_links(mut self, follow: bool) -> Self {
        self.follow_entities = follow;
        self
    }

    pub fn with_entity_matches(mut self, matching: bool) -> Self {
        self.match_entities = matching;
        self
    }

    pub fn with_reranking(mut self, reranking: Option<Reranking>) -> Self {
        self.reranking = reranking;
        self
    }

    pub fn with_memory_filter(mut self, filter: MemoryFilter) -> Self {
        self.memory_filter = Some(filter);
        self
    }

    pub fn with_memory<P: Into<Arc<Pack>>>(
        mut self,
        opened: Result<Option<P>>,
        cfg: MemoryConfig,
    ) -> Self {
        match opened {
            Ok(pack) => self.memory = pack.map(Into::into),
            Err(e) => self.memory_unavailable = Some(format!("{e:#}")),
        }
        self.memory_cfg = cfg;
        self
    }

    pub fn pack(&self) -> Option<&Pack> {
        self.pack.as_deref()
    }

    pub fn build(self) -> std::result::Result<Retriever, ScopeError> {
        let scope = self.rows_in_scope()?;
        Ok(Retriever {
            ranking: Ranking {
                lifecycles: self.lifecycles(),
                authority: self.authority(),
                weights: self.weights,
                memory: self.memory_cfg,
                now_secs: now_secs(),
            },
            store: self.store,
            embedder: self.embedder,
            pack: self.pack,
            memory: self.memory,
            memory_unavailable: self.memory_unavailable,
            scope,
            memory_filter: self.memory_filter,
            mounts: self.mounts,
            follow_entities: self.follow_entities,
            match_entities: self.match_entities,
            reranking: self.reranking,
        })
    }

    fn rows_in_scope(&self) -> std::result::Result<Option<RowSet>, ScopeError> {
        let total = self.pack.as_ref().map_or(0, |p| p.rows());
        let scoped = match &self.scope {
            Some(WantedScope { dir, wanted }) => {
                let reader = scope::Reader::open(dir).ok().flatten();
                Some(scope::row_set(reader.as_ref(), total, wanted)?)
            }
            None => None,
        };
        if self.excluded_rows.is_empty() {
            return Ok(scoped);
        }
        let mut rows = scoped.unwrap_or_else(|| RowSet::all(total));
        for &row in &self.excluded_rows {
            rows.remove(row);
        }
        Ok(Some(rows))
    }

    /// Resolved once, for the same reason the counts are resolved here: a
    /// per-query scan would sit on the hot path.
    ///
    /// Unconditional, unlike `authority` — there is no "lifecycle is off"
    /// switch. The multipliers ship at 1.0 for three of the four positions,
    /// so an all-`Current` map costs one query and multiplies by 1.0; the
    /// alternative is a superseded record reaching a prompt undemoted
    /// whenever expansion pulls it in, which is the defect this exists to
    /// stop. A failed query degrades to `Row`, which is exactly the
    /// behaviour before this existed.
    fn lifecycles(&self) -> LifecycleSource {
        match self
            .store
            .as_ref()
            .map(|store| store.all_lifecycles(&Default::default()))
        {
            Some(Ok(map)) => LifecycleSource::Store(map),
            _ => LifecycleSource::Row,
        }
    }

    /// Resolve the counts once, only when they will be used. Doing it per
    /// query would put a scan of the edge table on the hot path, and doing
    /// it when authority is off would pay for a signal nobody reads.
    fn authority(&self) -> Authority {
        if self.weights.authority <= 0.0 {
            return Authority::Off;
        }
        match (&self.store, &self.pack) {
            // A store is open, so use it: its map is keyed by document and
            // therefore covers graph-expanded hits, which carry no pack
            // row and so no `Hit.inbound`. A failed query degrades to
            // `Off`, exactly as it did when this was a tuple that stayed
            // at its default.
            (Some(store), _) => match store.inbound_link_counts() {
                Ok(counts) => {
                    let max = counts.values().copied().max().unwrap_or(0);
                    Authority::Store(counts, max)
                }
                Err(_) => Authority::Off,
            },
            // No store: the pack carries the same counts, per row, and
            // this is the whole point of `pack.links` — authority no
            // longer forces `Database::new` onto the prompt path. A
            // storeless retriever can only produce pack hits, so every hit
            // `rank_weight` sees has its count already attached.
            (None, Some(pk)) => Authority::Pack(pk.max_inbound()),
            // Neither backend: nothing to weight, same as authority off.
            (None, None) => Authority::Off,
        }
    }
}
