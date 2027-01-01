//! The retrieval pack: immutable, mmap'd artifacts the prompt path reads
//! instead of opening the database.
//!
//! `usearch` is quarantined here exactly as `lbug` is quarantined in
//! `src/shared/infrastructure/store/`, and for the same reason: its behaviour is established by
//! a standalone spike, not by its documentation.

mod builder;
pub mod entities;
pub mod graph;
pub mod links;
pub mod manifest;
pub mod postings;
pub mod records;
pub mod scope;
pub mod status;
pub mod used;
pub mod vectors;

pub use crate::shared::domain::analyze;
pub use builder::PackBuilder;

use crate::shared::infrastructure::pack;
use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet};
use std::path::Path;

use manifest::Manifest;
use records::Record;

pub const EXACT_SCOPE_ROWS: usize = 2048;

/// A published generation of retrieval artifacts, opened read-only.
///
/// `vecs` is `None` for a pack whose manifest declares `rows_with_vectors: 0`
/// — phase 1 of an asynchronous index, which publishes postings and records
/// before any embedding has happened. See `Pack::open` and `Pack::has_vectors`.
pub struct Pack {
    recs: records::Reader,
    vecs: Option<vectors::Reader>,
    fts: postings::Reader,
    links: links::Reader,
    status: Option<status::Reader>,
    used: Option<used::Reader>,
    graph: Option<graph::Reader>,
    entities: Option<entities::Reader>,
}

// `records::Reader` and `vectors::Reader` are mmap'd/usearch handles with no
// `Debug` of their own; a manual impl (rather than a derive, which would need
// the fields to be `Debug`) is only so `Result<Pack, _>::unwrap_err()` compiles
// in tests. Row count is the one fact worth printing.
impl std::fmt::Debug for Pack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pack")
            .field("rows", &self.recs.len())
            .finish()
    }
}

impl Pack {
    /// Open and validate. Every failure here is a REFUSAL, never a degraded
    /// open: a pack that disagrees with its manifest would return the right
    /// relevance attached to the wrong document, and nothing downstream could
    /// tell.
    ///
    /// The ONE exception: `pack.vec` is opened only when the manifest says
    /// `rows_with_vectors > 0`. A pack with none declared and no file on disk
    /// is phase 1 of an asynchronous index — postings and records published
    /// before any embedding has happened — and that is a state to serve, not
    /// refuse. A pack that DOES declare vectors but is missing `pack.vec`
    /// still refuses below, because `vectors::Reader::open` errors on the
    /// missing file exactly as it always has.
    pub fn open(dir: &Path, model_id: &str, dims: usize) -> Result<Pack> {
        let m = Manifest::read(dir)?;
        m.validate(model_id, dims)?;
        let recs = records::Reader::open(dir)?;
        let vecs = if m.rows_with_vectors > 0 {
            Some(vectors::Reader::open(dir, dims)?)
        } else {
            None
        };
        let fts = postings::Reader::open(dir)?;
        let links = links::Reader::open(dir)?;
        anyhow::ensure!(
            recs.len() == m.rows,
            "pack has {} record rows but its manifest claims {} — the vector \
             index and the records are from different generations; run \
             `rhebok index --reindex`",
            recs.len(),
            m.rows
        );
        anyhow::ensure!(
            fts.rows() == m.rows,
            "pack has postings over {} rows but its manifest claims {} — the \
             postings and the records are from different generations; run \
             `rhebok index --reindex`",
            fts.rows(),
            m.rows
        );
        // Same check, same reason, for the link counts: they are joined to the
        // records by the row ordinal and by nothing else, so a `pack.links`
        // from another generation would lift the wrong documents by the right
        // amounts — a wrong ORDER, silently, with the gate and the ordering
        // agreeing on it. Refuse.
        anyhow::ensure!(
            links.rows() == m.rows,
            "pack has link counts over {} rows but its manifest claims {} — the \
             link counts and the records are from different generations; run \
             `rhebok index --reindex`",
            links.rows(),
            m.rows
        );
        // OPTIONAL, unlike every other pack member: a pack published by a binary
        // that predates this file is valid and must open. Absent means "every
        // row Current" — never zeros meaning something else, which is why
        // `Lifecycle::Current` is the zero discriminant.
        //
        // Deliberately checked AFTER the three `ensure!`s above: on a
        // genuinely inconsistent pack (records/postings/links disagreeing
        // with the manifest), the real cause must reach the user first. A
        // `pack.status` row-count mismatch is comparatively harmless — it
        // only degrades ranking — so its warning must never print ahead of a
        // hard error naming the actual generation mismatch.
        let status = match status::Reader::open(dir) {
            Ok(r) if r.rows() == m.rows => Some(r),
            Ok(r) => {
                eprintln!(
                    "rhebok: pack.status covers {} rows but the pack has {} — \
                     ignoring it; every document will rank as current. \
                     Run `rhebok index --compact` to republish.",
                    r.rows(),
                    m.rows
                );
                None
            }
            Err(e)
                if e.downcast_ref::<std::io::Error>()
                    .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound) =>
            {
                None
            }
            Err(e) => {
                eprintln!(
                    "rhebok: pack.status unreadable ({e}); every document will rank as current"
                );
                None
            }
        };
        let used = match used::Reader::open(dir, m.rows) {
            Ok(r) => r,
            Err(e) => {
                eprintln!(
                    "rhebok: {e:#}; ignoring it, so no transcript decays. \
                     Run `rhebok index --compact` to republish."
                );
                None
            }
        };
        let graph = match graph::Reader::open(dir, m.rows) {
            Ok(r) => r,
            Err(e) => {
                eprintln!(
                    "rhebok: {e:#}; ignoring it, so graph expansion reads the database. \
                     Run `rhebok index --compact` to republish."
                );
                None
            }
        };
        let entities = graph.as_ref().and_then(|g| open_entities(dir, m.rows, g));
        Ok(Pack {
            recs,
            vecs,
            fts,
            links,
            status,
            used,
            graph,
            entities,
        })
    }

    /// Read row `row`'s record and attach its inbound link count and lifecycle.
    ///
    /// The one place these files are joined, and it is the row ordinal that
    /// joins them — `records::Reader::get`, `links::Reader::get`, and
    /// `status::Reader::get` are indexed by the same number, in the same call,
    /// with no key derived from the record's contents in between. `status` is
    /// `None` for a pack published before this file existed, in which case
    /// every row reads `Lifecycle::Current` — the zero-discriminant no-op.
    fn hydrate(&self, row: usize) -> Result<Record> {
        let mut r = self.recs.get(row)?;
        r.inbound = self.links.get(row);
        r.lifecycle = self
            .status
            .as_ref()
            .map_or(Default::default(), |s| s.get(row));
        r.last_used = self.used.as_ref().and_then(|u| u.get(row));
        Ok(r)
    }

    pub fn last_used_of(&self, chunk_id: &str) -> Option<i64> {
        let used = self.used.as_ref()?;
        let row = self.recs.find_by_chunk_id(chunk_id).ok()??;
        used.get(row)
    }

    /// The largest inbound link count in the corpus — `authority_lift`'s
    /// denominator, which is global rather than per-hit. See
    /// `links::Reader::max_inbound`.
    pub fn max_inbound(&self) -> u32 {
        self.links.max_inbound()
    }

    /// Whether this pack can serve vector search at all. `false` for phase 1
    /// of an asynchronous index — see `Pack::open`'s doc comment.
    pub fn has_vectors(&self) -> bool {
        self.vecs.is_some()
    }

    pub fn rows(&self) -> usize {
        self.recs.len()
    }

    pub fn has_graph(&self) -> bool {
        self.graph.is_some()
    }

    pub fn entities(&self) -> Option<&entities::Reader> {
        self.entities.as_ref()
    }

    pub fn entity_row_count(&self, entity: u32) -> Result<usize> {
        self.graph
            .as_ref()
            .context("this pack has no pack.graph to read entities from")?
            .entity_row_count(entity)
    }

    pub fn rows_of_entity(&self, entity: u32) -> Result<Vec<u32>> {
        self.graph
            .as_ref()
            .context("this pack has no pack.graph to read entities from")?
            .rows_of_entity(entity)
    }

    pub fn rows_mentioning(
        &self,
        entities: &[u32],
        q: &[f32],
        k: usize,
        scope: Option<&scope::RowSet>,
    ) -> Result<Vec<(Record, f32)>> {
        let Some(graph) = &self.graph else {
            return Ok(Vec::new());
        };
        let mut rarest_first = Vec::with_capacity(entities.len());
        for &entity in entities {
            rarest_first.push((graph.entity_row_count(entity)?, entity));
        }
        rarest_first.sort_unstable();
        let mut chosen: Vec<(usize, f32)> = Vec::with_capacity(k);
        for (_, entity) in rarest_first {
            let left = k.saturating_sub(chosen.len());
            if left == 0 {
                break;
            }
            let rows: Vec<usize> = graph
                .rows_of_entity(entity)?
                .into_iter()
                .map(|row| row as usize)
                .filter(|&row| {
                    scope.is_none_or(|s| s.contains(row)) && chosen.iter().all(|(c, _)| *c != row)
                })
                .collect();
            let picked: Vec<(usize, f32)> = match &self.vecs {
                Some(vecs) if !q.is_empty() => vecs.exact(q, left, rows.into_iter())?,
                _ => rows.into_iter().take(left).map(|row| (row, 0.0)).collect(),
            };
            chosen.extend(picked);
        }
        chosen
            .into_iter()
            .map(|(row, sim)| Ok((self.hydrate(row)?, sim)))
            .collect()
    }

    pub fn expand(
        &self,
        seeds: &[String],
        hops: u8,
        max_neighbors: usize,
        follow_entities: bool,
    ) -> Result<Vec<Record>> {
        let graph = self
            .graph
            .as_ref()
            .context("this pack has no pack.graph to expand from")?;
        let mut rows = Vec::with_capacity(seeds.len());
        for seed in seeds {
            if let Some(row) = self.recs.find_by_chunk_id(seed)? {
                rows.push(row as u32);
            }
        }
        graph
            .expand(&rows, hops, max_neighbors, follow_entities)?
            .into_iter()
            .map(|row| self.hydrate(row as usize))
            .collect()
    }

    pub fn linked_notes(
        &self,
        results: &[&str],
        q: &[f32],
        scope: Option<&scope::RowSet>,
    ) -> Result<Vec<(Record, f32, usize)>> {
        const FOLLOWED: usize = 5;
        let graph = self.graph.as_ref().context("this index has no links")?;
        let Some(vecs) = self.vecs.as_ref().filter(|_| !q.is_empty()) else {
            return Ok(Vec::new());
        };
        let links = graph.document_links()?;
        let mut seen = HashSet::new();
        let mut followed = Vec::new();
        for (result, chunk_id) in results.iter().enumerate() {
            if let Some(row) = self.recs.find_by_chunk_id(chunk_id)? {
                let doc = graph.doc_of(row as u32)?;
                let near = links
                    .get(doc as usize)
                    .context("pack.graph names a document it does not have")?;
                if seen.insert(doc) && !near.is_index_page() {
                    followed.push((near, result));
                }
            }
        }
        let mut via = HashMap::new();
        for (near, result) in followed.into_iter().take(FOLLOWED) {
            for linked in near.to.iter().chain(&near.from) {
                if seen.insert(*linked) && !links[*linked as usize].is_index_page() {
                    via.insert(*linked, result);
                }
            }
        }
        let mut rows_of: HashMap<u32, Vec<usize>> = HashMap::new();
        for row in (0..self.rows()).filter(|row| scope.is_none_or(|s| s.contains(*row))) {
            let doc = graph.doc_of(row as u32)?;
            if via.contains_key(&doc) {
                rows_of.entry(doc).or_default().push(row);
            }
        }
        let mut notes = Vec::with_capacity(rows_of.len());
        for (doc, rows) in rows_of {
            for (row, relevance) in vecs.exact(q, 1, rows.into_iter())? {
                notes.push((self.hydrate(row)?, relevance, via[&doc]));
            }
        }
        Ok(notes)
    }

    pub fn vector(&self, row: usize) -> Result<Option<Vec<f32>>> {
        self.vecs.as_ref().map(|v| v.vector(row)).transpose()
    }

    pub fn term_df(&self, term: &str) -> usize {
        self.fts.df(term)
    }

    pub fn rows_with_term(&self, term: &str) -> Vec<usize> {
        self.fts.rows_with(term)
    }

    pub fn row_of(&self, chunk_id: &str) -> Option<usize> {
        self.recs.find_by_chunk_id(chunk_id).ok().flatten()
    }

    pub fn search_in(
        &self,
        q: &[f32],
        k: usize,
        efs: usize,
        scope: Option<&scope::RowSet>,
    ) -> Result<Vec<(Record, f32)>> {
        let Some(scope) = scope else {
            return self.search(q, k, efs);
        };
        let mut hits: Vec<(Record, f32)> = self
            .nearest_rows(q, k, efs, scope)?
            .into_iter()
            .map(|(row, sim)| Ok((self.hydrate(row)?, sim)))
            .collect::<Result<Vec<_>>>()?;
        hits.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.chunk_id.cmp(&b.0.chunk_id))
        });
        Ok(hits)
    }

    pub fn nearest_rows(
        &self,
        q: &[f32],
        k: usize,
        efs: usize,
        scope: &scope::RowSet,
    ) -> Result<Vec<(usize, f32)>> {
        let Some(vecs) = &self.vecs else {
            return Ok(Vec::new());
        };
        if scope.len() <= EXACT_SCOPE_ROWS {
            vecs.exact(q, k, scope.iter())
        } else {
            vecs.search_filtered(q, k, efs, |row| scope.contains(row))
        }
    }

    pub fn bm25_in(
        &self,
        query: &str,
        k: usize,
        scope: Option<&scope::RowSet>,
    ) -> Result<Vec<(Record, f32)>> {
        let Some(scope) = scope else {
            return self.bm25(query, k);
        };
        self.fts
            .search_filtered(query, k, |row| scope.contains(row))
            .into_iter()
            .map(|(row, score)| Ok((self.hydrate(row)?, score)))
            .collect()
    }

    pub fn record(&self, row: usize) -> Result<Record> {
        self.hydrate(row)
    }

    pub fn document_sections(&self, doc_id: &str) -> Result<Vec<Record>> {
        let prefix = format!("{doc_id}:");
        let mut sections = Vec::new();
        for row in self.recs.first_row_at_or_after(&prefix)?..self.recs.len() {
            let record = self.hydrate(row)?;
            if !record.chunk_id.starts_with(&prefix) {
                break;
            }
            sections.push(record);
        }
        sections.sort_by_key(|r| section_number(&r.chunk_id));
        Ok(sections)
    }

    /// Search, then hydrate only the rows that survived.
    ///
    /// `efs` is threaded straight through to `vectors::Reader::search` — see
    /// its doc comment — so a caller on the pack path gets explicit per-tier
    /// control over search effort rather than a fixed default.
    ///
    /// Returns an empty result — never an error — when this pack has no
    /// vectors (`Pack::has_vectors` is `false`). A partial index is a
    /// declared state, and the caller (`Retriever::run`) must fall through to
    /// BM25 rather than fail the whole query over a stage that legitimately
    /// has nothing to contribute yet.
    ///
    /// The result is sorted by similarity DESCENDING, `chunk_id` ASCENDING,
    /// the same key `weight_and_order` uses downstream — this pack is the one
    /// vector search backend now, so nothing else needs to agree with it, but
    /// its own order must still be deterministic across calls.
    ///
    /// This is not about display order. `Retriever::run` seeds graph expansion
    /// from `vector_hits.iter().take(5)` — the RAW list, before any weighting
    /// or re-ordering — so an unstable order here changes WHICH chunks get
    /// expanded from run to run, and the pack is the path the prompt hook
    /// takes on every installation that has one. usearch returns its top-k
    /// best-first, but says nothing about ties, and ties are ordinary here
    /// rather than exotic: the index is f16-quantized, so distinct vectors
    /// routinely collapse onto bit-identical distances. Sorting in Rust,
    /// after hydration, rather than trusting the order the top-k heap
    /// happens to pop.
    pub fn search(&self, q: &[f32], k: usize, efs: usize) -> Result<Vec<(Record, f32)>> {
        let Some(vecs) = &self.vecs else {
            return Ok(Vec::new());
        };
        let mut hits: Vec<(Record, f32)> = vecs
            .search(q, k, efs)?
            .into_iter()
            .map(|(row, sim)| Ok((self.hydrate(row)?, sim)))
            .collect::<Result<Vec<_>>>()?;
        hits.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.chunk_id.cmp(&b.0.chunk_id))
        });
        Ok(hits)
    }

    /// BM25 search, then hydrate only the rows that survived.
    ///
    /// The `f32` returned is a BM25 score: ordinal and unbounded, never a
    /// `[0,1]` relevance. The caller must put it on `Hit.score`, never on
    /// `Hit.relevance` — that field means "never measured" (0.0) until the
    /// post-fusion measure stage backfills a real cosine, and every defect
    /// class this project has shipped came from conflating the two.
    ///
    /// `collect::<Result<Vec<_>>>()` below means one out-of-range row fails
    /// the whole result rather than silently dropping a hit — matching
    /// `search` above, and deliberately: a shortened result here is
    /// indistinguishable from an honest one.
    pub fn bm25(&self, query: &str, k: usize) -> Result<Vec<(Record, f32)>> {
        self.fts
            .search(query, k)
            .into_iter()
            .map(|(row, score)| Ok((self.hydrate(row)?, score)))
            .collect()
    }

    /// Cosine similarity between `query` and each named chunk's stored
    /// embedding — the pack's replacement for `IndexReader::cosine_for`, which is
    /// the LAST store call left on the tier-1 path (see module docs on why
    /// this task exists).
    ///
    /// Each requested id is located by `records::Reader::find_by_chunk_id`, a
    /// binary search over rows ordered by `chunk_id` (see `Pack::build`'s
    /// sortedness guard) — ~log2(rows) decodes per id instead of scanning the
    /// whole pack. A linear scan measured at 65.9ms for a 20-id request
    /// against the live 31k-row corpus, against 13.1ms for `IndexReader::cosine_for`
    /// — 5x slower than the call this stage exists to replace; the binary
    /// search is what makes this stage a net win again.
    ///
    /// Uses the SAME `(1 + s) / 2` scale as `vectors::Reader::search` and
    /// `IndexReader::cosine_for` — see `pack_vector_search_and_pack_measure_agree_on_the_same_chunk`
    /// in `tests/it/retrieve_primitives.rs` for what happens when the two
    /// writers of `relevance` disagree. An id this pack does not hold is
    /// left ABSENT from the map, never inserted at 0.0: `relevance` gates
    /// injection, and a fabricated zero is indistinguishable from a measured
    /// one.
    pub fn cosine_for(&self, query: &[f32], chunk_ids: &[String]) -> Result<HashMap<String, f32>> {
        let mut out = HashMap::new();
        // No vectors at all (phase 1, see `Pack::open`): every id is
        // unmeasurable, same as an id this pack does not hold at all — left
        // ABSENT below, never inserted at 0.0.
        let Some(vecs) = &self.vecs else {
            return Ok(out);
        };
        if query.is_empty() || chunk_ids.is_empty() {
            return Ok(out);
        }
        for id in chunk_ids {
            let Some(row) = self.recs.find_by_chunk_id(id)? else {
                continue;
            };
            let v = vecs.vector(row)?;
            if v.len() != query.len() {
                continue;
            }
            let dot: f32 = v.iter().zip(query).map(|(a, b)| a * b).sum();
            // (1 + s) / 2, NOT the raw cosine — see the doc comment above.
            out.insert(id.clone(), ((1.0 + dot) / 2.0).clamp(0.0, 1.0));
        }
        Ok(out)
    }
}

fn open_entities(dir: &Path, rows: usize, graph: &graph::Reader) -> Option<entities::Reader> {
    match read_entities(dir, rows, graph) {
        Ok(found) => found,
        Err(refusal) => {
            eprintln!("rhebok: {refusal}");
            None
        }
    }
}

pub fn read_entities(
    dir: &Path,
    rows: usize,
    graph: &graph::Reader,
) -> std::result::Result<Option<entities::Reader>, String> {
    let graph_entities = graph.entity_count();
    match entities::Reader::open(dir, rows) {
        Ok(Some(_)) if graph.entity_digest().is_none() => Ok(None),
        Ok(Some(r)) if r.len() != graph_entities => Err(format!(
            "pack.entities names {} entities but pack.graph links {graph_entities} — \
             ignoring it, so no entity is matched. Run `rhebok index --compact` to republish.",
            r.len()
        )),
        Ok(Some(r)) if graph.entity_digest() != Some(r.digest()) => Err(
            "pack.entities and pack.graph name different entities — they are from \
             different generations, so ignoring pack.entities and matching no entity. \
             Run `rhebok index --compact` to republish."
                .to_string(),
        ),
        Ok(found) => Ok(found),
        Err(e) => Err(format!(
            "{e:#}; ignoring it, so no entity is matched. \
             Run `rhebok index --compact` to republish."
        )),
    }
}

pub(crate) fn write_buffered(
    path: &Path,
    body: impl FnOnce(&mut std::io::BufWriter<std::fs::File>) -> std::io::Result<()>,
) -> Result<()> {
    let written = std::fs::File::create(path).and_then(|file| {
        let mut out = std::io::BufWriter::new(file);
        body(&mut out)?;
        out.into_inner().map_err(|e| e.into_error()).map(drop)
    });
    written.with_context(|| format!("write {}", path.display()))
}

/// Open the pack beside `db`, distinguishing "no pack was ever published" from
/// "a pack exists but cannot be trusted".
///
/// `Ok(None)` is a degrade: an index built before packs existed still opens,
/// falling back to a store-backed retriever that refuses loudly once a query
/// actually runs. `Err` is a refusal: a manifest is present but the pack it
/// names does not validate (wrong model, wrong dimensions, a missing or
/// truncated file, a row-count disagreement between the vector index and the
/// records) — reading it anyway would attach correct-looking relevance to the
/// wrong documents, and nothing downstream could tell. The distinction turns on
/// the manifest file alone, checked BEFORE `Pack::open` runs: `open` fails
/// identically whether the manifest is simply absent or is present but broken,
/// so the presence check has to happen out here for the two cases to be told
/// apart at all.
fn section_number(chunk_id: &str) -> i64 {
    chunk_id
        .rsplit_once(':')
        .and_then(|(_, n)| n.parse().ok())
        .unwrap_or(i64::MAX)
}

pub fn open_pack_for_reading(dir: &Path) -> Result<Option<Pack>> {
    if !dir.join(manifest::MANIFEST_FILE).exists() {
        return Ok(None);
    }
    let m = Manifest::read(dir)?;
    open_pack_beside(dir, &m.model_id, m.dims)
}

pub fn open_pack_beside(db: &Path, model_id: &str, dims: usize) -> Result<Option<Pack>> {
    if !db.join(manifest::MANIFEST_FILE).exists() {
        return Ok(None);
    }
    Pack::open(db, model_id, dims)
        .map(Some)
        .map_err(|e| pack::PackRefused(e.context("the pack beside this index is unusable")).into())
}

#[derive(Debug)]
pub struct PackRefused(pub anyhow::Error);

impl std::fmt::Display for PackRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:#}", self.0)
    }
}

impl std::error::Error for PackRefused {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
