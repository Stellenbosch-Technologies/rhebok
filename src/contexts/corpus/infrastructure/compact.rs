use crate::contexts::corpus::domain::index_stats::IndexStats;
use crate::contexts::corpus::infrastructure::publish::{
    doc_ids_of, prune_usage_to, row_chunk_ids, usage_for_pack, vectorless_unless_complete,
};
use crate::contexts::corpus::infrastructure::scopes::write_scopes;
use crate::shared::domain::config::Config;
use crate::shared::infrastructure::files::publish_shadow;
use crate::shared::infrastructure::index_paths::IndexPaths;
use crate::shared::infrastructure::pack;
use crate::shared::infrastructure::store::{self, IndexReader, IndexWriter};
use anyhow::{Context, Result};

pub struct SourceSnapshot {
    pub model_id: String,
    pub meta: Vec<(String, String)>,
    pub docs: Vec<store::query::DocumentRow>,
    pub chunks: Vec<store::query::ChunkRow>,
    pub next_chunk: Vec<(String, String)>,
    pub links_to: Vec<(String, String, String)>,
    pub mentions: Vec<(String, String, String)>,
    pub derived_from: Vec<(String, String)>,
}

fn read_source(cfg: &Config, live: &std::path::Path) -> Result<SourceSnapshot> {
    let src = IndexReader::open(live, cfg.embed.dimensions)
        .context("compact: no live index to compact — run `rhebok index` first")?;
    let model_id = src.get_meta("embed_model")?.ok_or_else(|| {
        anyhow::anyhow!(
            "compact: the live index has no `embed_model` recorded; run `rhebok index` first"
        )
    })?;
    Ok(SourceSnapshot {
        model_id,
        meta: src.all_meta()?,
        docs: src.all_document_rows()?,
        chunks: src.all_chunk_rows()?,
        next_chunk: src.all_next_chunk_edges()?,
        links_to: src.all_links_to_edges()?,
        mentions: src.all_mentions_edges()?,
        derived_from: src.all_derived_from_edges()?,
    })
}

/// Test-only path to `read_source`; `compact_swap` stays private.
#[doc(hidden)]
pub fn read_source_for_test(cfg: &Config, live: &std::path::Path) -> Result<SourceSnapshot> {
    read_source(cfg, live)
}

const COPY_BATCH: usize = 2_000;

fn copy_in_batches<T>(
    dst: &IndexWriter,
    rows: &[T],
    write: impl Fn(&IndexWriter, &T) -> Result<()>,
) -> Result<()> {
    for batch in rows.chunks(COPY_BATCH) {
        dst.in_transaction(|store| batch.iter().try_for_each(|row| write(store, row)))?;
    }
    Ok(())
}

pub fn copy_snapshot(dst: &IndexWriter, snap: &SourceSnapshot) -> Result<()> {
    copy_in_batches(dst, &snap.meta, |s, (k, v)| s.set_meta(k, v))?;
    copy_in_batches(dst, &snap.docs, |s, d| s.create_document_row(d))?;
    copy_in_batches(dst, &snap.chunks, |s, c| s.create_chunk_row(c))?;
    copy_in_batches(dst, &snap.next_chunk, |s, (a, b)| s.link_next_chunk(a, b))?;
    copy_in_batches(dst, &snap.links_to, |s, (from, to, kind)| {
        s.link_documents(from, to, kind)
    })?;
    copy_in_batches(dst, &snap.mentions, |s, (chunk_id, name, kind)| {
        s.create_mentions_without_checking(chunk_id, [(name.as_str(), kind.as_str())])
    })?;
    copy_in_batches(dst, &snap.derived_from, |s, (doc_id, domain)| {
        s.attach_source(doc_id, domain)
    })
}

pub(crate) fn compact_swap(cfg: &Config, live: &std::path::Path) -> Result<IndexStats> {
    let snap = read_source(cfg, live)?;
    let model_id = snap.model_id.clone();

    let shadow = IndexPaths::of(live).shadow();
    let _ = std::fs::remove_dir_all(&shadow);

    let indexed_docs: std::collections::HashSet<String>;
    let stats = {
        let dst = IndexWriter::open(&shadow, cfg.embed.dimensions)?;

        // `embed_model`/`schema_version` (and anything future) carry across
        // verbatim — compaction never touches the embedder or the schema, so
        // there is nothing here to re-derive them from.
        let (document_count, chunk_count) = (snap.docs.len(), snap.chunks.len());
        copy_snapshot(&dst, &snap)?;

        // Built into the shadow before the rename, exactly like the
        // corpus-based path — so the database and the pack publish as one
        // generation. A pack that fails to build must abort the swap.
        let pack_rows = vectorless_unless_complete(dst.all_rows_for_pack()?);
        indexed_docs = doc_ids_of(&pack_rows);
        // From `dst`: every `LINKS_TO` edge was copied above, and the pack
        // must describe the database it is published beside.
        let inbound = dst.inbound_link_counts()?;
        // From `dst`, same reasoning as `inbound` above.
        let lifecycles = dst.all_lifecycles(&inbound)?;
        let row_ids = row_chunk_ids(&pack_rows);
        pack::PackBuilder::new(&shadow, &model_id, cfg.embed.dimensions)
            .rows(pack_rows)
            .inbound_links(inbound)
            .lifecycles(lifecycles)
            .usage(usage_for_pack(live))
            .build()?;
        pack::graph::write(&shadow, &row_ids, &dst.graph_for_pack()?)?;
        write_scopes(&shadow, &dst, cfg);

        IndexStats {
            // Nothing was added, updated or pruned — compaction copies the
            // live rows unchanged, so every document is reported the same
            // way an incremental run reports one it found nothing new in.
            skipped: document_count,
            chunks: chunk_count,
            chunks_reused: chunk_count,
            ..Default::default()
        }
        // `dst` drops here, releasing the shadow database's file lock
        // before the rename below.
    };

    publish_shadow(live, &shadow)?;
    prune_usage_to(live, &indexed_docs);
    Ok(stats)
}

/// Total bytes of every file under `dir`, recursively. Best-effort: an
/// unreadable entry contributes 0 rather than failing the whole walk — this
/// is a reporting figure (`rhebok index --compact`'s before/after line), not a
/// correctness input.
pub fn dir_size(dir: &std::path::Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return total;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if let Ok(ft) = entry.file_type() {
            if ft.is_dir() {
                total += dir_size(&path);
            } else if let Ok(meta) = entry.metadata() {
                total += meta.len();
            }
        }
    }
    total
}
