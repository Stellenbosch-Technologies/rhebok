# Corpus

**`rhebok index` runs at nice 10** (`corpus::lower_priority`), so a prompt's
hook is not starved by an index on a 4-core machine. The cost: under CPU
contention the indexer is descheduled more, and it holds lbug's file lock —
which blocks every store reader — for longer.

**A backfill embeds with the database closed.** `backfill_vectors` takes
`IndexLock` and opens the store to read a batch, drops both, embeds, then
takes them again to write. It reads 1,024 chunks a round and embeds them 64
at a time, yielding to a waiting prompt before each 64 and stopping at the
time budget, so a round's database work is paid once per 1,024 chunks while a
prompt still waits for at most one 64-chunk request. On the CPU a 64-chunk
batch takes about 13 s, and
holding the store that long blocked status, the dashboard and every tier 2-4
search for the whole of a first local index. Before it writes, it re-reads
each chunk with `IndexReader::still_pending` and keeps a vector only if the chunk
still has no vector and the same text, so an index run that changed a note
during the embed never gets a vector for the old text.

**A finished backfill republishes only the pack.** Once the backlog is empty,
`republish_pack` copies the database files into the shadow unchanged, builds
the pack beside them from that copy, and publishes the pair with the same
rename an index run uses. It used to run a full `--compact`, which rewrote
every row into a new database. That reclaimed the space the vector writes
left behind, and it no longer happens: on the 10,000-document sample the
database was 638 MB after a backfill against 384 MB after a compacting one.
`rhebok index --compact` still reclaims it.
