pub mod index_reader;
pub mod index_writer;
pub mod query;
pub mod schema;

pub use index_reader::IndexReader;
pub use index_writer::IndexWriter;
pub use query::StatusSnapshot;

use lbug::{LogicalType, Value};

#[derive(Debug, thiserror::Error)]
#[error(
    "an older version of rhebok built this database with a vector index that only lbug's `vector` \
     extension can remove, and the extension could not be loaded from {}. Nothing was changed. Run \
     `rhebok index --compact` to rebuild the index without it, or `rhebok memory rebuild` if this \
     is the memory store; neither needs the extension",
    extension_dir.display()
)]
pub struct LegacyVectorIndex {
    pub extension_dir: std::path::PathBuf,
}

#[derive(Debug, thiserror::Error)]
#[error("no index at {} — run `rhebok index` first", path.display())]
pub struct NoIndex {
    pub path: std::path::PathBuf,
}

/// Builds the FLOAT[N] value for an embedding. Verified in Spike 1: it is
/// `Value::Array` with an explicit LogicalType discriminant, NOT `Value::List`.
pub(crate) fn float_array(v: &[f32]) -> Value {
    Value::Array(
        LogicalType::Float,
        v.iter().map(|f| Value::Float(*f)).collect(),
    )
}

/// Read a stored `FLOAT[N]` back into a Rust vector.
///
/// The write side (`float_array`) is `Value::Array`; the read side has to
/// accept `Value::List` too, because the binding does not guarantee which
/// variant a projected array column comes back as.
pub(crate) fn as_f32_vec(v: &Value) -> Option<Vec<f32>> {
    let items = match v {
        Value::Array(_, items) | Value::List(_, items) => items,
        _ => return None,
    };
    items
        .iter()
        .map(|x| match x {
            Value::Float(f) => Some(*f),
            Value::Double(d) => Some(*d as f32),
            _ => None,
        })
        .collect()
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// Row extraction. Verified in Spike 1: `QueryResult` is
// `Iterator<Item = Vec<Value>>`. Rows are INDEXED and PATTERN MATCHED — there is
// no `row.get(n)?.as_string()` accessor. These four helpers are the only place
// that shape is known.
pub(crate) fn as_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        _ => None,
    }
}

pub(crate) fn as_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Int64(i) => Some(*i),
        _ => None,
    }
}

pub(crate) fn as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Double(d) => Some(*d),
        Value::Float(f) => Some(*f as f64),
        Value::Int64(i) => Some(*i as f64),
        _ => None,
    }
}

fn first_string(mut r: lbug::QueryResult<'_>) -> Option<String> {
    r.next().and_then(|row| row.first().and_then(as_string))
}

fn first_i64(mut r: lbug::QueryResult<'_>) -> Option<i64> {
    r.next().and_then(|row| row.first().and_then(as_i64))
}

fn string_pairs(r: lbug::QueryResult<'_>) -> Vec<(String, String)> {
    r.filter_map(|row| Some((as_string(row.first()?)?, as_string(row.get(1)?)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    // FTS has no equivalent here any more: schema version 3 dropped
    // `fts_body` and lbug's FTS index along with it (the pack serves BM25
    // now), so `IndexReader::fts_search` errors outright rather than querying an
    // index this store no longer builds — see its own tests.
    use super::*;
    use crate::shared::domain::model::{Chunk, Document, SourceType};

    /// `backfill_vectors` (`backfill.rs`) is resumable ONLY because
    /// `chunks_without_vectors` re-derives its answer from the store on every
    /// call — never from anything held in memory across calls. This pins
    /// that directly: embed one of three pending chunks, then confirm the
    /// VERY NEXT call reflects it, without any store reopen in between.
    ///
    /// Mutation-tested by hand: replacing the query in
    /// `chunks_without_vectors` with a `once_cell`-style cache computed on
    /// the first call and reused after (returning the same 3 chunks both
    /// times, ignoring the `set_chunk_embedding` in between) makes this test
    /// fail its second assertion (`after.len()` stays 3, not 2) — a clean,
    /// fast, deterministic failure with no test-runner hang. See the task 3
    /// report for what was actually run.
    #[test]
    fn chunks_without_vectors_reflects_a_write_made_since_the_last_call() {
        let dir = tempfile::tempdir().unwrap();
        let store = IndexWriter::open(dir.path(), 4).unwrap();
        let doc = Document::new(SourceType::Markdown, "file:///a.md", "A", "hello");
        store.upsert_document(&doc).unwrap();
        let chunks: Vec<Chunk> = (0..3)
            .map(|i| Chunk {
                id: Chunk::id(&doc.id, i),
                doc_id: doc.id.clone(),
                ord: i,
                text: format!("chunk {i}"),
                embed_text: format!("chunk {i}"),
                heading_path: "".into(),
                page_no: None,
            })
            .collect();
        // The empty-vector sentinel: published with no embedding, exactly
        // like `rhebok index --no-embed` writes a real chunk.
        let vecs = vec![Vec::new(); chunks.len()];
        store.insert_chunks(&doc.id, &chunks, &vecs).unwrap();

        let before = store.chunks_without_vectors(10).unwrap();
        assert_eq!(before.len(), 3, "all three must start pending");

        // Embed exactly one, the way one batch of `backfill_vectors` does.
        store
            .set_chunk_embedding(&before[0].0, &[1.0, 0.0, 0.0, 0.0])
            .unwrap();

        let after = store.chunks_without_vectors(10).unwrap();
        assert_eq!(
            after.len(),
            2,
            "chunks_without_vectors must re-derive the backlog from the \
             store on every call, not cache it — a cached answer would still \
             report 3 pending here"
        );
        assert!(
            !after.iter().any(|(id, _)| id == &before[0].0),
            "the chunk that was just embedded must not still be reported pending"
        );
    }

    /// `link_documents`'s doc comment explains why its edge uses `MERGE`, not
    /// `CREATE`: unbounded duplicate accumulation across repeated `rhebok
    /// index` runs is the exact defect that made `MERGE` necessary. That
    /// guarantee is tested for `LINKS_TO`
    /// (`resolve_links_is_idempotent_across_repeated_index_runs` in
    /// `tests/it/index_graph.rs`), but `attach_source`'s `DERIVED_FROM` edge and
    /// `mention_entity`'s `MENTIONS` edge use the identical `MERGE` pattern
    /// with no equivalent guard. This test counts edges directly via `exec`
    /// (available only inside the store folder)
    /// rather than through a public accessor that only proves "at least one
    /// exists".
    #[test]
    fn attach_source_and_mention_entity_are_idempotent_across_repeated_runs() {
        let dir = tempfile::tempdir().unwrap();
        let store = IndexWriter::open(dir.path(), 4).unwrap();

        let doc = Document::new(SourceType::Web, "https://example.com/x", "X", "body");
        store.upsert_document(&doc).unwrap();
        let chunk = Chunk {
            id: Chunk::id(&doc.id, 0),
            doc_id: doc.id.clone(),
            ord: 0,
            text: "hello".into(),
            embed_text: "hello".into(),
            heading_path: "".into(),
            page_no: None,
        };
        store
            .insert_chunks(
                &doc.id,
                std::slice::from_ref(&chunk),
                &[vec![1.0, 0.0, 0.0, 0.0]],
            )
            .unwrap();

        for _ in 0..4 {
            store.attach_source(&doc.id, "example.com").unwrap();
            store.mention_entity(&chunk.id, "Alice", "person").unwrap();
        }

        let mut derived = store
            .exec(
                "MATCH (:Document {id: $id})-[r:DERIVED_FROM]->(:Source) RETURN count(r)",
                vec![("id", Value::String(doc.id.clone()))],
            )
            .unwrap();
        assert_eq!(
            derived.next().and_then(|row| row.first().and_then(as_i64)),
            Some(1),
            "repeated attach_source calls must not accumulate duplicate DERIVED_FROM edges"
        );

        let mut mentions = store
            .exec(
                "MATCH (:Chunk {id: $id})-[r:MENTIONS]->(:Entity) RETURN count(r)",
                vec![("id", Value::String(chunk.id.clone()))],
            )
            .unwrap();
        assert_eq!(
            mentions.next().and_then(|row| row.first().and_then(as_i64)),
            Some(1),
            "repeated mention_entity calls must not accumulate duplicate MENTIONS edges"
        );
    }

    #[test]
    fn create_mentions_without_checking_links_each_entity_once_per_chunk_and_shares_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = IndexWriter::open(dir.path(), 4).unwrap();
        let doc = Document::new(SourceType::Markdown, "file:///x.md", "X", "body");
        store.upsert_document(&doc).unwrap();
        let chunks: Vec<Chunk> = (0..2)
            .map(|ord| Chunk {
                id: Chunk::id(&doc.id, ord),
                doc_id: doc.id.clone(),
                ord,
                text: "hello".into(),
                embed_text: format!("hello {ord}"),
                heading_path: "".into(),
                page_no: None,
            })
            .collect();
        store
            .insert_chunks(&doc.id, &chunks, &[Vec::new(), Vec::new()])
            .unwrap();

        store
            .create_mentions_without_checking(
                &chunks[0].id,
                [("Alice", "name"), ("Bob", "name"), ("Alice", "name")],
            )
            .unwrap();
        store
            .create_mentions_without_checking(&chunks[1].id, [("Alice", "name")])
            .unwrap();

        let mut edges = store.all_mentions_edges().unwrap();
        edges.sort();
        let edge =
            |chunk: &Chunk, name: &str| (chunk.id.clone(), name.to_string(), "name".to_string());
        let mut expected = vec![
            edge(&chunks[0], "Alice"),
            edge(&chunks[0], "Bob"),
            edge(&chunks[1], "Alice"),
        ];
        expected.sort();
        assert_eq!(edges, expected);
        let entities = store
            .exec("MATCH (e:Entity) RETURN count(e)", vec![])
            .unwrap()
            .next()
            .and_then(|row| row.first().and_then(as_i64));
        assert_eq!(entities, Some(2), "both chunks must share one Alice node");
    }
}
