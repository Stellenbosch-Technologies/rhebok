use super::{analyze, links, manifest, postings, records, status, used, vectors};
use crate::shared::domain::lifecycle::Lifecycle;
use crate::shared::domain::usage;
use anyhow::Result;
use manifest::Manifest;
use records::Record;
use std::collections::HashMap;
use std::path::Path;

/// Write a complete generation. Callers build into a directory that is
/// about to be renamed into place, so a partially written pack is never
/// visible to a reader.
///
/// `inbound` is `IndexReader::inbound_link_counts` — inbound `LINKS_TO` count
/// keyed by document id, holding only the documents that have at least
/// one. It is flattened here into one count PER ROW (`pack.links`) so the
/// read path joins it by the row ordinal like everything else; see
/// `links`'s module docs for why a doc_id-keyed side table was rejected.
/// The corpus maximum is taken over the MAP, not over the rows, so it
/// equals the number `Retriever::with_weights` used to compute from the
/// store even when a linked document has no chunks.
///
/// `lifecycles` is `IndexReader::all_lifecycles` — `doc_id -> Lifecycle` for the
/// documents that declare a `status:` and are not `Current`. Flattened
/// here into one byte PER ROW (`pack.status`), joined by the row ordinal
/// exactly as `inbound` is, and written as a versioned SIDE-FILE rather
/// than a pack member — see `status`'s module docs for why.
#[must_use]
pub struct PackBuilder<'a> {
    dir: &'a Path,
    model_id: &'a str,
    dims: usize,
    rows: Vec<(Record, Vec<f32>)>,
    inbound: HashMap<String, u32>,
    lifecycles: HashMap<String, Lifecycle>,
    usage: usage::Map,
}

impl<'a> PackBuilder<'a> {
    pub fn new(dir: &'a Path, model_id: &'a str, dims: usize) -> Self {
        Self {
            dir,
            model_id,
            dims,
            rows: Vec::new(),
            inbound: HashMap::new(),
            lifecycles: HashMap::new(),
            usage: usage::Map::new(),
        }
    }

    pub fn rows(mut self, rows: Vec<(Record, Vec<f32>)>) -> Self {
        self.rows = rows;
        self
    }

    pub fn inbound_links(mut self, inbound: HashMap<String, u32>) -> Self {
        self.inbound = inbound;
        self
    }

    pub fn lifecycles(mut self, lifecycles: HashMap<String, Lifecycle>) -> Self {
        self.lifecycles = lifecycles;
        self
    }

    pub fn usage(mut self, usage: usage::Map) -> Self {
        self.usage = usage;
        self
    }

    pub fn build(self) -> Result<()> {
        let Self {
            dir,
            model_id,
            dims,
            rows,
            inbound,
            lifecycles,
            usage,
        } = self;
        let (recs, vecs): (Vec<Record>, Vec<Vec<f32>>) = rows.into_iter().unzip();
        // `records::Reader::find_by_chunk_id` binary-searches these rows, which
        // is only correct if they are sorted by `chunk_id` ascending. They are
        // supposed to be: `IndexReader::all_rows_for_pack` ends `ORDER BY c.id`
        // precisely so the pack can rely on this order. A silent violation
        // here would make the binary search return wrong-or-missing rows on
        // the read path with nothing to say why, so it is checked once, at
        // build time, for one comparison per row.
        for w in recs.windows(2) {
            anyhow::ensure!(
                w[0].chunk_id <= w[1].chunk_id,
                "pack records are not sorted by chunk_id ({:?} appears before {:?}) — \
                 Pack::cosine_for's binary search requires the ORDER BY c.id that \
                 IndexReader::all_rows_for_pack promises",
                w[0].chunk_id,
                w[1].chunk_id
            );
        }
        // `IndexReader::all_rows_for_pack` includes a chunk with no embedding as an
        // EMPTY vector rather than skipping it (it must still be searchable
        // by BM25), so `dims`-length is what actually distinguishes "has a
        // vector" from "does not" here.
        let rows_with_vectors = vecs.iter().filter(|v| v.len() == dims).count();
        // Three shapes reach this point: every row has a vector (the normal
        // case), no row does (phase 1 of an asynchronous index — see
        // `Manifest::rows_with_vectors`), or a MIX of the two — reachable if
        // `--no-embed` runs incrementally against an index that already had
        // some embedded chunks: unchanged chunks keep their real vectors,
        // newly written ones get none. usearch itself COULD hold a sparse
        // index (its keys are explicit row ordinals, not required to be
        // contiguous — skipping the empty rows here and adding only the real
        // ones at their true position is technically buildable). This
        // refuses the mix anyway, because nothing on the READ side is ready
        // for it yet: `Pack::cosine_for` calls `vectors::Reader::vector(row)`
        // for a hit found by BM25 or graph expansion, and that call hard-
        // errors (`ensure!(n == 1, ...)`) the moment `row` was never added —
        // turning one BM25 hit that happens to land on an unembedded chunk
        // into a failure of the WHOLE measure stage. Teaching that path to
        // treat a missing row as "unmeasurable" (the same way it already
        // treats an id the pack does not hold at all) is what sparse support
        // would need, and it is deliberately out of scope here rather than
        // shipped half-verified. Refuse loudly instead of publishing
        // something the read side cannot serve correctly.
        let builds_vectors = match rows_with_vectors {
            0 => {
                // Phase 1: no `pack.vec` at all, matching `Pack::open`'s
                // expectation that a manifest declaring zero vectors need not
                // find the file on disk.
                false
            }
            n if n == recs.len() => true,
            n => anyhow::bail!(
                "pack build: {n} of {} rows have a vector — a mixed pack is not \
                 supported (see Pack::build's doc comment on why). Run `rhebok index \
                 --backfill` to finish embedding the rest before the next publish, or \
                 `rhebok index --reindex --no-embed` to discard and republish vectorless",
                recs.len()
            ),
        };
        records::write(dir, &recs)?;
        let mut postings = postings::Builder::default();
        for r in &recs {
            postings.add_row(&analyze::analyze(&r.text));
        }
        postings.write(dir)?;
        // One count per row, in row-ordinal order, from the document each row
        // belongs to. A document absent from the map has no inbound links —
        // `IndexReader::inbound_link_counts` only returns the ones that do — and 0
        // is what `authority_lift` already treats as "not linked", so the
        // absence needs no special case.
        let link_counts: Vec<u32> = recs
            .iter()
            .map(|r| inbound.get(&r.doc_id).copied().unwrap_or(0))
            .collect();
        links::write(
            dir,
            &link_counts,
            inbound.values().copied().max().unwrap_or(0),
        )?;
        // Same row-ordinal join as `link_counts` above.
        let statuses: Vec<Lifecycle> = recs
            .iter()
            .map(|r| lifecycles.get(&r.doc_id).copied().unwrap_or_default())
            .collect();
        status::write(dir, &statuses)?;
        let last_used: Vec<i64> = recs
            .iter()
            .map(|r| usage.get(&r.doc_id).and_then(|u| u.last_used).unwrap_or(0))
            .collect();
        used::write(dir, &last_used)?;
        let rows = recs.len();
        drop(recs);
        if builds_vectors {
            vectors::build(dir, dims, &vecs)?;
        }
        Manifest {
            format: manifest::FORMAT,
            model_id: model_id.to_string(),
            dims,
            rows,
            rows_with_vectors,
            analyzer: analyze::ANALYZER.to_string(),
            // INERT. Nothing writes these and nothing reads them; they are not
            // defence in depth and must not be read as such. The only
            // cross-file guard is the row count checked in `open`.
            //
            // They are not populated because there is no consumer that could
            // afford them: verifying a content hash in `open` would mean
            // hashing the whole record blob and vector index on every prompt,
            // and `open` is the hot path this pack exists to make cheap — the
            // same milliseconds `efs` and the reader-DDL fix were spent
            // recovering. A populated-but-never-read field would mislead more
            // than an empty one, not less.
            //
            // What can actually desynchronise the two files today: nothing.
            // `build` writes both from one collection in one call, and
            // `reindex` publishes the directory by a single rename. The
            // row count catches the reachable case — a directory corrupted or
            // hand-assembled afterwards. Whether to drop these fields in a
            // format bump, or keep them as offline diagnostic metadata `open`
            // never reads, is an open decision.
            vec_sha: String::new(),
            rec_sha: String::new(),
        }
        .write(dir)
    }
}
