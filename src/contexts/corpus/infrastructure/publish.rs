use crate::shared::infrastructure::pack;

pub(crate) fn row_chunk_ids(rows: &[(pack::records::Record, Vec<f32>)]) -> Vec<String> {
    rows.iter().map(|(r, _)| r.chunk_id.clone()).collect()
}

pub(crate) fn doc_ids_of(
    rows: &[(pack::records::Record, Vec<f32>)],
) -> std::collections::HashSet<String> {
    rows.iter()
        .map(|(record, _)| record.doc_id.clone())
        .collect()
}

pub(crate) fn prune_usage_to(
    live: &std::path::Path,
    indexed_docs: &std::collections::HashSet<String>,
) {
    match crate::contexts::corpus::usage::retain_indexed(live, indexed_docs) {
        Ok(0) => {}
        Ok(n) => eprintln!("rhebok: dropped usage records for {n} documents no longer indexed"),
        Err(e) => eprintln!("rhebok: could not prune usage records — {e:#}"),
    }
}

/// Rebuilds the shadow from the LIVE STORE's own rows — documents, chunks
/// (with their stored embeddings), and every edge — instead of from the
/// corpus. This is what `--compact` means: `reindex(_, FromScratch)`
/// already builds a fresh shadow and publishes it by rename, but it re-reads
/// and re-embeds the whole corpus, which costs hours at ~40 chunks/s. Reading
/// the live database instead costs no Ollama time at all, and it cannot lose
/// a document that is still indexed but whose source file has moved or been
/// deleted — compaction never consults the filesystem.
///
/// Called from inside `reindex`, after the lock is already held, so
/// it does not acquire one itself.
///
/// `db.stamps` (the corpus stat fingerprint) is deliberately left untouched:
/// compaction never looks at the filesystem, so the previous run's
/// fingerprints are still exactly correct. Overwriting them — with an empty
/// map, say — would make the next real `rhebok index` re-read (though not
/// re-embed; content hashes are preserved) every document for no reason.
pub(crate) fn usage_for_pack(live: &std::path::Path) -> crate::shared::domain::usage::Map {
    crate::contexts::corpus::usage::load(live).unwrap_or_else(|e| {
        eprintln!("rhebok: usage map unreadable, publishing with no decay — {e:#}");
        crate::shared::domain::usage::Map::new()
    })
}

pub(crate) fn vectorless_unless_complete(
    rows: Vec<(pack::records::Record, Vec<f32>)>,
) -> Vec<(pack::records::Record, Vec<f32>)> {
    let missing = rows.iter().filter(|(_, vector)| vector.is_empty()).count();
    if missing == 0 {
        return rows;
    }
    if missing < rows.len() {
        eprintln!(
            "rhebok: {missing} of {} chunks have no vector yet, so this pack answers by keywords only; run `rhebok index --backfill` to restore vector search",
            rows.len()
        );
    }
    rows.into_iter()
        .map(|(record, _)| (record, Vec::new()))
        .collect()
}
