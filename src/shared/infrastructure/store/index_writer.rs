use super::index_reader::{system_config, IndexReader};
use super::{first_i64, float_array, now_secs, query, schema, string_pairs, LegacyVectorIndex};
use crate::shared::domain::model::{Chunk, Document};
use anyhow::{Context, Result};
use lbug::Value;
use std::path::Path;

fn lbug_extension_dir() -> std::path::PathBuf {
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_default()
        .join(".lbdb/extension")
}

pub struct IndexWriter {
    reader: IndexReader,
}

impl std::ops::Deref for IndexWriter {
    type Target = IndexReader;

    fn deref(&self) -> &IndexReader {
        &self.reader
    }
}

impl From<IndexWriter> for IndexReader {
    fn from(writer: IndexWriter) -> IndexReader {
        writer.reader
    }
}

/// What a re-index actually wrote, so callers can report it and tests can pin it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChunkDelta {
    pub inserted: usize,
    pub deleted: usize,
    pub kept: usize,
    pub inserted_ids: Vec<String>,
}

impl IndexWriter {
    pub fn open(path: &Path, dims: usize) -> Result<IndexWriter> {
        std::fs::create_dir_all(path)
            .with_context(|| format!("create store directory {}", path.display()))?;
        let writer = IndexWriter {
            reader: IndexReader::opened(path, system_config())?,
        };
        writer.drop_legacy_vector_index()?;
        writer.init_schema(dims)?;
        Ok(writer)
    }

    pub fn in_transaction<T>(&self, work: impl FnOnce(&Self) -> Result<T>) -> Result<T> {
        let already_inside = self
            .commits
            .inside_explicit_transaction
            .load(std::sync::atomic::Ordering::Relaxed);
        if already_inside {
            return work(self);
        }
        self.exec_literal("BEGIN TRANSACTION")?;
        self.commits
            .inside_explicit_transaction
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let outcome = work(self);
        self.commits
            .inside_explicit_transaction
            .store(false, std::sync::atomic::Ordering::Relaxed);
        match outcome {
            Ok(value) => {
                self.exec_literal("COMMIT")?;
                Ok(value)
            }
            Err(e) => {
                let _ = self.exec_literal("ROLLBACK");
                Err(e)
            }
        }
    }

    fn load_vector_extension(&self) -> Result<()> {
        if self.exec("LOAD EXTENSION vector", vec![]).is_ok() {
            return Ok(());
        }
        self.exec("INSTALL vector", vec![])
            .and_then(|_| self.exec("LOAD EXTENSION vector", vec![]))
            .map(|_| ())
            .map_err(|e| {
                e.context(LegacyVectorIndex {
                    extension_dir: lbug_extension_dir(),
                })
            })
    }

    pub fn init_schema(&self, dims: usize) -> Result<()> {
        // `dims` is a usize from config, not user text — safe to format, and DDL
        // cannot take a parameter for an array width.
        for stmt in schema::ddl(dims) {
            self.exec(&stmt, vec![])
                .with_context(|| format!("ddl: {stmt}"))?;
        }
        Ok(())
    }

    fn drop_legacy_vector_index(&self) -> Result<()> {
        if !self.has_legacy_vector_index()? {
            return Ok(());
        }
        self.load_vector_extension()?;
        self.exec_literal(schema::LEGACY_VEC_DROP).context(
            "could not drop the legacy `chunk_vec` vector index found on this database — \
             leaving it in place risks a SIGSEGV the next time a chunk is written with no \
             embedding (see `schema::LEGACY_VEC_DROP`)",
        )?;
        Ok(())
    }

    /// Replaces the Document node and re-links its own edges (`TAGGED`) — it no
    /// longer deletes this document's chunks first. Chunk lifetime belongs to
    /// `replace_chunks`, which is why this went from calling `delete_document`
    /// (whose first step is `DETACH DELETE` on every chunk) to a narrower
    /// delete that touches only the `Document` node. `upsert_document` used to
    /// throw every chunk away on every call, so a transcript that gained one
    /// message rewrote all ~50 of its chunks; lbug cannot reclaim the space the
    /// old rows occupied, so the file grew by the whole document every run.
    ///
    /// `DETACH DELETE d` below still removes every edge touching the OLD
    /// Document node, including the `HAS_CHUNK` edges to chunks that are about
    /// to be kept unchanged — it just leaves the Chunk nodes themselves alone.
    /// `replace_chunks` restores the `HAS_CHUNK` edge for every kept chunk (see
    /// its comment) precisely to repair that severance; without it, a kept
    /// chunk's row and vector would survive but become unreachable from the
    /// document, which every retrieval query joins through.
    pub fn upsert_document(&self, d: &Document) -> Result<()> {
        // Capture the INBOUND links before the delete, and restore them after.
        //
        // `DETACH DELETE d` removes edges in BOTH directions. Outbound ones are
        // meant to go — this document's own links, tags and source are rebuilt
        // from `d` on the way back. Inbound ones are collateral damage: they
        // belong to OTHER documents, they are not this call's to discard, and
        // nothing else rebuilds them. `resolve_links` writes edges in
        // `for d in docs` over the documents it is handed, and the incremental
        // path hands it only the CHANGED ones — so an unchanged A that links to
        // a changed B lost `A -> B` on B's re-index and never got it back.
        //
        // Measured on the live index before this: the vault held 67 resolvable
        // inbound wikilinks and the store held 44 — 23 destroyed, and the loss
        // was monotonic, since every re-index of a linked-to document dropped
        // more. `rhebok add` already carried a fix for the same defect by
        // re-resolving against the whole corpus (see `corpus/application/commands/add_document.rs`); doing that
        // on the incremental path would mean a full `discover`, re-parsing every
        // source file, which is exactly the cost the stat fingerprint exists to
        // avoid. Repairing the edge here is O(inbound) and needs no re-parse.
        //
        // This is the same shape, and the same remedy, as the `HAS_CHUNK`
        // severance `replace_chunks` repairs with `MERGE` — see its comment.
        // `LINKS_TO` is the only edge table with `TO Document`, so it is the
        // only inbound kind there is to save.
        let inbound = string_pairs(self.exec(
            "MATCH (a:Document)-[r:LINKS_TO]->(:Document {id: $id}) RETURN a.id, r.kind",
            vec![("id", Value::String(d.id.clone()))],
        )?);
        self.exec(
            "MATCH (d:Document {id: $id}) DETACH DELETE d",
            vec![("id", Value::String(d.id.clone()))],
        )?;
        let meta = serde_json::to_string(&d.meta)?;
        self.exec(
            "CREATE (d:Document {id: $id, uri: $uri, title: $title, \
             source_type: $st, content_hash: $hash, indexed_at: $at, meta: $meta})",
            vec![
                ("id", Value::String(d.id.clone())),
                ("uri", Value::String(d.uri.clone())),
                ("title", Value::String(d.title.clone())),
                ("st", Value::String(d.source_type.as_str().to_string())),
                ("hash", Value::String(d.content_hash.clone())),
                ("at", Value::Int64(now_secs())),
                ("meta", Value::String(meta)),
            ],
        )?;
        for t in &d.tags {
            self.exec(
                "MERGE (:Tag {name: $name})",
                vec![("name", Value::String(t.clone()))],
            )?;
            self.exec(
                "MATCH (d:Document {id: $id}), (t:Tag {name: $name}) CREATE (d)-[:TAGGED]->(t)",
                vec![
                    ("id", Value::String(d.id.clone())),
                    ("name", Value::String(t.clone())),
                ],
            )?;
        }
        // Restore what the delete took from other documents. `MERGE`, not
        // `CREATE`: the source document may be re-indexed in the same run and
        // re-resolve the same link itself, and a second `CREATE` would leave two
        // identical edges — the duplicate-edge defect `link_documents` is
        // already `MERGE` to avoid.
        for (from, kind) in inbound {
            self.link_documents(&from, &d.id, &kind)?;
        }
        Ok(())
    }

    /// `vecs[i]` empty (`len() == 0`) is the sentinel for "no embedding yet" —
    /// phase 1 of an asynchronous index (`rhebok index --no-embed`) writes
    /// every new chunk this way, and `IndexReader::chunks_without_vectors` finds
    /// them again later by the `c.embedding IS NULL` this produces. A real
    /// embedding is never zero-length (the embedder always returns exactly
    /// `dims` floats), so the two cases cannot collide.
    ///
    /// The `embedding` property is OMITTED from the CREATE map entirely in
    /// that case, rather than set to some placeholder value: verified
    /// against real lbug 0.19.1 that an omitted property on `CREATE` reads
    /// back as NULL, and that `all_rows_for_pack`'s `as_f32_vec` (which
    /// matches only `Value::Array`/`Value::List`) already treats that NULL
    /// as "no vector" — the same predicate `chunks_without_vectors` queries
    /// with `IS NULL`.
    pub fn insert_chunks(&self, doc_id: &str, chunks: &[Chunk], vecs: &[Vec<f32>]) -> Result<()> {
        anyhow::ensure!(chunks.len() == vecs.len(), "chunk/vector count mismatch");
        for (c, v) in chunks.iter().zip(vecs) {
            let ehash = Document::content_hash(&c.embed_text);
            if v.is_empty() {
                self.exec(
                    "CREATE (c:Chunk {id: $id, doc_id: $doc, ord: $ord, text: $text, \
                     embed_hash: $ehash, heading_path: $hp, page_no: $page})",
                    vec![
                        ("id", Value::String(c.id.clone())),
                        ("doc", Value::String(c.doc_id.clone())),
                        ("ord", Value::Int64(c.ord)),
                        ("text", Value::String(c.text.clone())),
                        ("ehash", Value::String(ehash)),
                        ("hp", Value::String(c.heading_path.clone())),
                        ("page", Value::Int64(c.page_no.unwrap_or(-1))),
                    ],
                )?;
            } else {
                self.exec(
                    "CREATE (c:Chunk {id: $id, doc_id: $doc, ord: $ord, text: $text, \
                     embed_hash: $ehash, heading_path: $hp, page_no: $page, \
                     embedding: $emb})",
                    vec![
                        ("id", Value::String(c.id.clone())),
                        ("doc", Value::String(c.doc_id.clone())),
                        ("ord", Value::Int64(c.ord)),
                        ("text", Value::String(c.text.clone())),
                        ("ehash", Value::String(ehash)),
                        ("hp", Value::String(c.heading_path.clone())),
                        ("page", Value::Int64(c.page_no.unwrap_or(-1))),
                        ("emb", float_array(v)),
                    ],
                )?;
            }
            self.exec(
                "MATCH (d:Document {id: $doc}), (c:Chunk {id: $id}) CREATE (d)-[:HAS_CHUNK]->(c)",
                vec![
                    ("doc", Value::String(doc_id.to_string())),
                    ("id", Value::String(c.id.clone())),
                ],
            )?;
        }
        // NEXT_CHUNK adjacency replaces text overlap.
        for w in chunks.windows(2) {
            self.exec(
                "MATCH (a:Chunk {id: $a}), (b:Chunk {id: $b}) CREATE (a)-[:NEXT_CHUNK]->(b)",
                vec![
                    ("a", Value::String(w[0].id.clone())),
                    ("b", Value::String(w[1].id.clone())),
                ],
            )?;
        }
        Ok(())
    }

    pub fn insert_chunks_of_a_new_document(
        &self,
        doc_id: &str,
        chunks: &[Chunk],
        vecs: &[Vec<f32>],
    ) -> Result<ChunkDelta> {
        self.insert_chunks(doc_id, chunks, vecs)?;
        Ok(ChunkDelta {
            inserted: chunks.len(),
            inserted_ids: chunks.iter().map(|c| c.id.clone()).collect(),
            ..ChunkDelta::default()
        })
    }

    /// Fills in the vector for a chunk published with none — phase 2 of an
    /// asynchronous index (`backfill_vectors` in `backfill.rs`). Touches only
    /// `embedding`; text, hashes and every edge are left exactly as phase 1
    /// wrote them.
    ///
    /// Verified against real lbug 0.19.1 (not merely assumed from the CREATE
    /// side): `SET` on a row whose `embedding` was NULL persists across a
    /// fresh `IndexWriter::open`, which is what lets `backfill_vectors` close and
    /// reopen the store between batches without losing the update.
    pub fn set_chunk_embeddings(&self, embeddings: &[(String, Vec<f32>)]) -> Result<()> {
        self.in_transaction(|store| {
            for (chunk_id, v) in embeddings {
                store.set_chunk_embedding(chunk_id, v)?;
            }
            Ok(())
        })
    }

    pub fn set_chunk_embedding(&self, chunk_id: &str, v: &[f32]) -> Result<()> {
        self.exec(
            "MATCH (c:Chunk {id: $id}) SET c.embedding = $emb",
            vec![
                ("id", Value::String(chunk_id.to_string())),
                ("emb", float_array(v)),
            ],
        )?;
        Ok(())
    }

    /// Deletes one chunk and every edge touching it (`HAS_CHUNK`, `NEXT_CHUNK`,
    /// `MENTIONS`). `DETACH DELETE` is required, not optional: a chunk removed
    /// without its edges leaves dangling relationships that `expand` would
    /// still traverse.
    pub fn delete_chunk(&self, id: &str) -> Result<()> {
        self.exec(
            "MATCH (c:Chunk {id: $id}) DETACH DELETE c",
            vec![("id", Value::String(id.to_string()))],
        )?;
        Ok(())
    }

    /// Write only the chunks that changed.
    ///
    /// `upsert_document` used to delete every chunk of the document and the
    /// re-insert wrote them all back under the same ids. lbug cannot reclaim the
    /// space the old rows occupied — `CHECKPOINT` frees 0 bytes and `VACUUM` does
    /// not exist — so the file grew by the whole document on every run. Measured on
    /// the live index: ~584 KB of file per net-new chunk, against ~6 KB of content.
    ///
    /// A chunk is unchanged when its id is present and the hash of its `embed_text`
    /// matches. That is the same text the embedding was computed from, so an
    /// unchanged hash means both the row and its vector are still correct.
    pub fn replace_chunks(
        &self,
        doc_id: &str,
        chunks: &[Chunk],
        vecs: &[Vec<f32>],
    ) -> Result<ChunkDelta> {
        anyhow::ensure!(chunks.len() == vecs.len(), "chunk/vector count mismatch");
        let existing = self.chunk_hashes(doc_id)?;
        let mut delta = ChunkDelta::default();

        let incoming: std::collections::HashSet<&str> =
            chunks.iter().map(|c| c.id.as_str()).collect();
        for id in existing.keys() {
            if !incoming.contains(id.as_str()) {
                self.delete_chunk(id)?;
                delta.deleted += 1;
            }
        }

        for (c, v) in chunks.iter().zip(vecs) {
            let want = Document::content_hash(&c.embed_text);
            match existing.get(&c.id) {
                Some(have) if *have == want => {
                    // The row and its vector are still correct, but
                    // `upsert_document`'s `DETACH DELETE` on the old Document
                    // node severed the `HAS_CHUNK` edge to this chunk along
                    // with everything else — restore it (idempotently; `MERGE`
                    // rather than `CREATE`, so a chunk kept across several
                    // runs in a row never accumulates duplicate edges).
                    self.exec(
                        "MATCH (d:Document {id: $doc}), (c:Chunk {id: $id}) \
                         MERGE (d)-[:HAS_CHUNK]->(c)",
                        vec![
                            ("doc", Value::String(doc_id.to_string())),
                            ("id", Value::String(c.id.clone())),
                        ],
                    )?;
                    delta.kept += 1;
                    continue;
                }
                Some(_) => {
                    self.delete_chunk(&c.id)?;
                    delta.deleted += 1;
                }
                None => {}
            }
            self.insert_chunks(doc_id, std::slice::from_ref(c), std::slice::from_ref(v))?;
            delta.inserted += 1;
            delta.inserted_ids.push(c.id.clone());
        }

        // NEXT_CHUNK adjacency depends on neighbours that may not have
        // changed, so it is rebuilt from the full final chunk list rather
        // than the changed subset — a chunk that kept its own hash can still
        // have gained or lost a neighbour.
        self.exec(
            "MATCH (:Chunk {doc_id: $doc})-[r:NEXT_CHUNK]->(:Chunk) DELETE r",
            vec![("doc", Value::String(doc_id.to_string()))],
        )?;
        for w in chunks.windows(2) {
            self.exec(
                "MATCH (a:Chunk {id: $a}), (b:Chunk {id: $b}) CREATE (a)-[:NEXT_CHUNK]->(b)",
                vec![
                    ("a", Value::String(w[0].id.clone())),
                    ("b", Value::String(w[1].id.clone())),
                ],
            )?;
        }

        Ok(delta)
    }

    /// Creates a `Document` node with EXACTLY the given fields, including
    /// `indexed_at` — which `upsert_document` stamps with `now_secs()` on
    /// every call, but which compaction must carry across unchanged, since
    /// copying an existing generation is not a new indexing event.
    ///
    /// Unlike `upsert_document`, this does not `DETACH DELETE` first: it
    /// assumes the destination has no node with this id yet, which is true
    /// only for a fresh compaction shadow. Tags are recreated as `TAGGED`
    /// edges the same way `upsert_document` creates them.
    pub fn create_document_row(&self, row: &query::DocumentRow) -> Result<()> {
        self.exec(
            "CREATE (d:Document {id: $id, uri: $uri, title: $title, source_type: $st, \
             content_hash: $hash, indexed_at: $at, meta: $meta})",
            vec![
                ("id", Value::String(row.id.clone())),
                ("uri", Value::String(row.uri.clone())),
                ("title", Value::String(row.title.clone())),
                ("st", Value::String(row.source_type.clone())),
                ("hash", Value::String(row.content_hash.clone())),
                ("at", Value::Int64(row.indexed_at)),
                ("meta", Value::String(row.meta.clone())),
            ],
        )?;
        for t in &row.tags {
            self.exec(
                "MERGE (:Tag {name: $name})",
                vec![("name", Value::String(t.clone()))],
            )?;
            self.exec(
                "MATCH (d:Document {id: $id}), (t:Tag {name: $name}) CREATE (d)-[:TAGGED]->(t)",
                vec![
                    ("id", Value::String(row.id.clone())),
                    ("name", Value::String(t.clone())),
                ],
            )?;
        }
        Ok(())
    }

    /// Creates a `Chunk` node with the EXACT stored `embed_hash` and
    /// `embedding` — never recomputed. A normal `insert_chunks` derives
    /// `embed_hash` from `embed_text`, but that field is not stored anywhere
    /// as of schema version 3 (see `schema.rs`), so a row read back from the
    /// store (`IndexReader::all_chunk_rows`) has no text left to recompute it from;
    /// carrying the hash across is the only correct option, and it is also
    /// the point of compaction — no embedding is ever recomputed either.
    ///
    /// Also creates the `HAS_CHUNK` edge from `row.doc_id`. `NEXT_CHUNK`
    /// adjacency is NOT created here — it is rebuilt separately, from the
    /// edges read off the live store (`IndexReader::all_next_chunk_edges`), not
    /// re-derived from insertion order.
    pub fn create_chunk_row(&self, row: &query::ChunkRow) -> Result<()> {
        if row.embedding.is_empty() {
            // Compaction reads its rows back from a live store, and that
            // store may still be mid-backfill (`rhebok index --compact` is not
            // gated on the backlog being empty), so a row with no embedding
            // reaches here. The property is OMITTED, the same way
            // `insert_chunks` omits it, rather than handed `float_array(&[])`.
            // That is not a silent wrong value: lbug 0.19.1 REFUSES it
            // outright with `Binder exception: Cannot change parameter
            // expression data type from FLOAT[0] to FLOAT[4]` (observed while
            // mutation-testing
            // `create_chunk_row_writes_a_missing_embedding_as_null_not_an_
            // empty_array`). So the old code could not copy such a row at
            // all; this branch is what lets it be copied, as the NULL that
            // `chunks_without_vectors` looks for, keeping the backfill
            // backlog intact across the copy.
            self.exec(
                "CREATE (c:Chunk {id: $id, doc_id: $doc, ord: $ord, text: $text, \
                 embed_hash: $ehash, heading_path: $hp, page_no: $page})",
                vec![
                    ("id", Value::String(row.id.clone())),
                    ("doc", Value::String(row.doc_id.clone())),
                    ("ord", Value::Int64(row.ord)),
                    ("text", Value::String(row.text.clone())),
                    ("ehash", Value::String(row.embed_hash.clone())),
                    ("hp", Value::String(row.heading_path.clone())),
                    ("page", Value::Int64(row.page_no.unwrap_or(-1))),
                ],
            )?;
        } else {
            self.exec(
                "CREATE (c:Chunk {id: $id, doc_id: $doc, ord: $ord, text: $text, \
                 embed_hash: $ehash, heading_path: $hp, page_no: $page, embedding: $emb})",
                vec![
                    ("id", Value::String(row.id.clone())),
                    ("doc", Value::String(row.doc_id.clone())),
                    ("ord", Value::Int64(row.ord)),
                    ("text", Value::String(row.text.clone())),
                    ("ehash", Value::String(row.embed_hash.clone())),
                    ("hp", Value::String(row.heading_path.clone())),
                    ("page", Value::Int64(row.page_no.unwrap_or(-1))),
                    ("emb", float_array(&row.embedding)),
                ],
            )?;
        }
        self.exec(
            "MATCH (d:Document {id: $doc}), (c:Chunk {id: $id}) CREATE (d)-[:HAS_CHUNK]->(c)",
            vec![
                ("doc", Value::String(row.doc_id.clone())),
                ("id", Value::String(row.id.clone())),
            ],
        )?;
        Ok(())
    }

    /// Creates one `NEXT_CHUNK` edge between two chunks that already exist.
    /// Compaction uses this to rebuild adjacency from the pairs read off the
    /// live store (`IndexReader::all_next_chunk_edges`) rather than re-deriving it
    /// from ordinal order, so a sequence with a gap is reproduced exactly.
    pub fn link_next_chunk(&self, from: &str, to: &str) -> Result<()> {
        self.exec(
            "MATCH (a:Chunk {id: $a}), (b:Chunk {id: $b}) CREATE (a)-[:NEXT_CHUNK]->(b)",
            vec![
                ("a", Value::String(from.to_string())),
                ("b", Value::String(to.to_string())),
            ],
        )?;
        Ok(())
    }

    pub fn delete_document(&self, id: &str) -> Result<()> {
        self.in_transaction(|store| {
            store.exec(
                "MATCH (:Document {id: $id})-[:HAS_CHUNK]->(c:Chunk) DETACH DELETE c",
                vec![("id", Value::String(id.to_string()))],
            )?;
            store.exec(
                "MATCH (d:Document {id: $id}) DETACH DELETE d",
                vec![("id", Value::String(id.to_string()))],
            )?;
            Ok(())
        })
    }

    pub fn set_meta(&self, k: &str, v: &str) -> Result<()> {
        self.exec(
            "MATCH (m:IndexMeta {key: $k}) DELETE m",
            vec![("k", Value::String(k.to_string()))],
        )?;
        self.exec(
            "CREATE (:IndexMeta {key: $k, value: $v})",
            vec![
                ("k", Value::String(k.to_string())),
                ("v", Value::String(v.to_string())),
            ],
        )?;
        Ok(())
    }

    /// Idempotent by design. `resolve_links` runs over EVERY document on every
    /// index run, including ones skipped by the content hash — and `upsert_document`
    /// only clears edges for documents that actually changed. With `CREATE`, a
    /// user whose SessionStart hook indexes daily accumulates one duplicate edge
    /// per wikilink per session, without bound. Measured: 4 index runs produced
    /// 4 identical LINKS_TO edges between the same pair.
    pub fn link_documents(&self, from: &str, to: &str, kind: &str) -> Result<()> {
        self.exec(
            "MATCH (a:Document {id: $from}), (b:Document {id: $to}) \
             MERGE (a)-[:LINKS_TO {kind: $kind}]->(b)",
            vec![
                ("from", Value::String(from.to_string())),
                ("to", Value::String(to.to_string())),
                ("kind", Value::String(kind.to_string())),
            ],
        )?;
        Ok(())
    }

    /// `MERGE`s the `Source` node so repeated calls for the same domain don't
    /// duplicate it, then creates a `DERIVED_FROM` edge from the document.
    pub fn attach_source(&self, doc_id: &str, domain: &str) -> Result<()> {
        self.exec(
            "MERGE (:Source {domain: $domain})",
            vec![("domain", Value::String(domain.to_string()))],
        )?;
        self.exec(
            "MATCH (d:Document {id: $id}), (s:Source {domain: $domain}) \
             MERGE (d)-[:DERIVED_FROM]->(s)",
            vec![
                ("id", Value::String(doc_id.to_string())),
                ("domain", Value::String(domain.to_string())),
            ],
        )?;
        Ok(())
    }

    /// `MERGE`s the `Entity` node (keyed by a deterministic `kind:name` id so
    /// repeated mentions of the same entity collapse onto one node), then
    /// creates a `MENTIONS` edge from the chunk.
    pub fn mention_entity(&self, chunk_id: &str, name: &str, kind: &str) -> Result<()> {
        let eid = format!("{kind}:{name}");
        self.exec(
            "MERGE (:Entity {id: $eid, name: $name, kind: $kind})",
            vec![
                ("eid", Value::String(eid.clone())),
                ("name", Value::String(name.to_string())),
                ("kind", Value::String(kind.to_string())),
            ],
        )?;
        self.exec(
            "MATCH (c:Chunk {id: $cid}), (e:Entity {id: $eid}) MERGE (c)-[:MENTIONS]->(e)",
            vec![
                ("cid", Value::String(chunk_id.to_string())),
                ("eid", Value::String(eid)),
            ],
        )?;
        Ok(())
    }

    pub fn create_mentions_without_checking<'a>(
        &self,
        chunk_id: &str,
        mentions: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<()> {
        let mut written = std::collections::HashSet::new();
        for (name, kind) in mentions {
            let eid = format!("{kind}:{name}");
            if !written.insert(eid.clone()) {
                continue;
            }
            self.exec(
                "MATCH (c:Chunk {id: $cid}) \
                 MERGE (e:Entity {id: $eid}) ON CREATE SET e.name = $name, e.kind = $kind \
                 CREATE (c)-[:MENTIONS]->(e)",
                vec![
                    ("cid", Value::String(chunk_id.to_string())),
                    ("eid", Value::String(eid)),
                    ("name", Value::String(name.to_string())),
                    ("kind", Value::String(kind.to_string())),
                ],
            )?;
        }
        Ok(())
    }

    pub fn clear_extracted_mentions(&self) -> Result<usize> {
        let mut cleared = 0;
        for kind in crate::shared::domain::entity_names::EXTRACTOR_KINDS {
            let kind = Value::String(kind.to_string());
            let edges = self.exec(
                "MATCH (:Chunk)-[r:MENTIONS]->(e:Entity {kind: $kind}) RETURN count(r)",
                vec![("kind", kind.clone())],
            )?;
            cleared += first_i64(edges).unwrap_or(0) as usize;
            self.exec(
                "MATCH (e:Entity {kind: $kind}) DETACH DELETE e",
                vec![("kind", kind)],
            )?;
        }
        Ok(cleared)
    }

    pub fn delete_meta(&self, k: &str) -> Result<()> {
        self.exec(
            "MATCH (m:IndexMeta {key: $k}) DELETE m",
            vec![("k", Value::String(k.to_string()))],
        )?;
        Ok(())
    }
}
