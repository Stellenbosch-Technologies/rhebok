# Corpus

**`rhebok index` runs at nice 10** (`corpus::lower_priority`), so a prompt's
hook is not starved by an index on a 4-core machine. The cost: under CPU
contention the indexer is descheduled more, and it holds lbug's file lock —
which blocks every store reader — for longer.

**A backfill embeds with the database closed.** `backfill_vectors` takes
`IndexLock` and opens the store to read a batch, drops both, embeds, then
takes them again to write. On the CPU a 64-chunk batch takes about 13 s, and
holding the store that long blocked status, the dashboard and every tier 2-4
search for the whole of a first local index. Before it writes, it re-reads
each chunk with `IndexReader::still_pending` and keeps a vector only if the chunk
still has no vector and the same text, so an index run that changed a note
during the embed never gets a vector for the old text.
