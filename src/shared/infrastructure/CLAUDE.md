# The store and the pack

**Every auto-committed statement is a full disk flush.** `IndexReader::exec` runs
each statement as its own transaction, and each lbug commit ends in
`WAL::waitForDurabilityNoLock` → `fcntl(F_FULLFSYNC)` on macOS. The indexer
writes at least three statements per chunk, so on the maintainer's corpus a
fresh `--no-embed` index of 1,632 documents and 74,143 chunks spent 72% of
its 1,267 s in that call, measured with macOS `sample`. The writer loop in `index_documents_with`
now runs each document's `upsert_document` and `replace_chunks` inside
`IndexWriter::in_transaction`, and the same index took 196 s, with recall identical
at every tier. Dropping the wrapper changes no result, only time, so
`IndexReader` counts the write statements that commit on their own
(`autocommitted_writes`, writes only: `PreparedStatement::is_read_only`
excludes reads, which never flush), and
`the_write_loop_commits_no_write_outside_a_transaction`
(`tests/it/incremental_index.rs`) asserts the loop adds none.
`BEGIN TRANSACTION`, `COMMIT` and `ROLLBACK` go through `exec_literal`
(`conn.query`), not `exec`.

The other per-row write paths are wrapped the same way, and each has a test
that asserts it adds no autocommitted write: `--compact` copies in
transactions of `COPY_BATCH` rows (`copy_snapshot`, measured 1,279 s → 233 s
over 74,143 chunks with vectors), `--backfill` sets each batch's embeddings
in one (`IndexWriter::set_chunk_embeddings`), `resolve_links` writes its edges in
one, `delete_document` deletes a document and its chunks in one, and
`MemoryRepository::write` applies every change of a memory save, edit or
delete in one. `in_transaction` joins a transaction that is already open
instead of issuing a second `BEGIN`, because these compose: `delete_document`
runs inside `prune_missing` and inside a memory write. Only a memory import
runs the indexer. A new per-row write path that does not use the wrapper costs a
full flush per statement and nothing will fail; check `autocommitted_writes`
in its test.

**`IndexReader::exec` caches prepared statements, except the ones lbug binds at
prepare time.** Re-preparing the same Cypher for every chunk was the largest
remaining cost after the flush. On a frozen copy of the maintainer's corpus (1,757
documents, 85,376 chunks), a fresh `--no-embed` index ran 102 s and 102 s with
the cache against 194 s without it, run in the order cache, none, cache, and
peak RSS fell from 2.40 GB to 1.14-1.26 GB. The cache is keyed by the statement text,
held in a `Mutex` because the MCP server moves an `IndexReader` across threads, and
cleared in `IndexReader::drop` before the connection is dropped. lbug's
`PreparedStatement` is not `Send`; `CachedStatement` asserts it is, which
holds only because a cached statement is only ever executed through the
connection that prepared it, under that mutex. `is_cacheable` refuses `CALL`
statements and DDL. A `CALL` table function is evaluated when the statement is
PREPARED: with `CALL SHOW_INDEXES()` cached, `has_legacy_vector_index` kept
reporting `chunk_vec` after `drop_legacy_vector_index` had dropped it, and
the test that opens a legacy database caught it. That drop is not
housekeeping. Older binaries built `chunk_vec`, an HNSW index on
`Chunk`, and databases they wrote still carry it. A chunk written with a NULL
`embedding` beside that index (`rhebok index --no-embed`, then `--backfill`)
makes lbug's HNSW insert read a missing vector and the process dies with
SIGSEGV inside a write transaction, which can leave an empty database.
`IndexWriter::open` (the write path, never `IndexReader::open`) therefore checks
`SHOW_INDEXES` and drops `chunk_vec` on every open, and it must keep doing so
although nothing in this tree creates the index any more: the hazard lives
in databases already on disk. Check for the index through the catalog, never
with `strings` on the database file, because lbug never reclaims space and a
dropped index's name survives as dead bytes. So the `CALL` exclusion is not
an optimisation to tune. `indexing_more_documents_prepares_no_new_statements`
pins that the cache is used.

**A `MENTIONS` edge written with `MERGE` costs more the more edges exist, so
extracted mentions are written with `CREATE`.** `mention_entity` ran two
statements per mention, a `MERGE` of the `Entity` and a `MERGE` of the edge, and
the edge's `MERGE` is what slowed: on a synthetic store with six mentions per
chunk it went from 116 to 87 chunks a second between 10,240 and 30,000 chunks,
and on the EnterpriseRAG-Bench corpus (511,962 documents, 2.41 million chunks)
the full extraction pass fell from 113 to 42 chunks a second in its first
75,000 chunks, on course for about two days. Writing the entity alone ran at
2,683 chunks a second and an edge `CREATE` stayed flat as the table grew.
`IndexWriter::create_mentions_without_checking` is one statement per distinct
mention, `MERGE` for the entity and `CREATE` for the edge, at 547 chunks a
second over 30,720 synthetic chunks. It does not check for an edge that is already there, so
only three callers may use it, each for a chunk that has no extracted edge
yet: the full pass in `extract_everything`, which runs
`clear_extracted_mentions` first; `mention_inserted`, which sees only chunks
inserted in this run, a changed one after `delete_chunk` removed it with its edges; and `copy_snapshot`, which copies into an empty shadow.
`mention_entity` keeps the checking `MERGE` for project mentions, which
`resolve_links` writes again on every run. A caller that passes a chunk with
edges already in place creates duplicates and nothing fails.
`changing_the_extractor_re_extracts_without_embedding` catches the full pass
without its clear, and `a_compacted_copy_keeps_every_mention_once` catches a
copy that writes a mention twice. The extractor already returns one mention per
key, so the writer's own de-duplication of a repeated mention is pinned only by
`create_mentions_without_checking_links_each_entity_once_per_chunk_and_shares_it`.
A single-threaded connection made these small writes about 1.5 to 2 times faster
again (237 against 116 chunks a second with `mention_entity`, 650 against 442
with the new writer), because lbug wakes its whole thread pool for every
statement; that is not done here, because the same writer also runs the large
scans of the pack build.

**The pack build's memory peak is `all_rows_for_pack`, and lbug's buffer pool
cannot be capped to fix it.** Every store opens with lbug's default pool, 80%
of physical RAM (12.8 GB on a 16 GB machine), and the one query that reads every
chunk for the pack was the whole peak: RSS checkpoints put it at +1.04 GB on a
fresh 85k-chunk `--no-embed` index and +1.15 GB on a 74k-chunk `--compact`
with vectors, against about 280 MB of records and vectors kept in Rust.
Capping the pool through `SystemConfig::buffer_pool_size` was tried at 512,
256 and 128 MB, and every pack query failed with `Buffer manager exception:
Unable to allocate memory! The buffer pool is full`, because lbug materialises
the result and sorts it in that pool. Do not cap it without streaming the
query first. What did work: `all_rows_for_pack` reads each document's `uri`,
`title`, `source_type` and `meta` once (`documents_for_pack`), reads chunks
without those columns and without `ORDER BY`, and joins and sorts in Rust.
Three alternating pairs on a frozen 86,287-chunk corpus: peak RSS 1.54-1.58 GB
before, 0.87-0.97 GB after, wall time unchanged, and a `--compact` of the same
database produced byte-identical pack files with both binaries.
`pack_rows_come_back_sorted_by_chunk_id_with_their_own_documents_fields` pins
the Rust-side sort and the join.

**A read query that projects `c.text` reads every chunk's text unless it
reaches the chunk by primary key.** lbug 0.19.1 plans `c.id IN $ids`, a second
`MATCH` over `HAS_CHUNK`, and a variable-length walk from `$seeds` alike: a
`SCAN_NODE_TABLE` of all of `Chunk` with every projected column, hash-joined
against the seed side. Only `c.id = $id` becomes a `PRIMARY_KEY_SCAN`.
`IndexReader::expand` used to project `HIT_RETURN` straight from its two walks, so
every tier-2-4 search built a hash table of the whole corpus's text to return
at most twelve rows: a tier-3 search peaked at 310 MB on a 30k-chunk sandbox
and 735 MB on a 100k-chunk one, and the native app measured 1.4-1.5 GB on the
live index. The walks now return only `c.id`, `c.doc_id` and `c.ord`, and
`IndexReader::hydrate` fetches the chosen ids by primary key: 152 and 231 MB on the
same two sandboxes, with byte-identical results over 1,780 expanded hits.

The walks themselves read the whole `Chunk` table too, because they started
from `s.id IN $seeds`. They now anchor each seed with `s.id = $idN` and put one
branch per seed into a single `UNION ALL` statement, and `IndexReader::hydrate` does
the same for its ids. `UNWIND $seeds AS sid MATCH (s:Chunk {id: sid})` does
NOT use the key: on the live 20,689-chunk index it made the adjacent walk take
2.4 s and touch 119,830 rows, against about 30 ms before. The link walk is
written as fixed-length `-[r1:LINKS_TO]->` chains, one per hop count, not
`LINKS_TO*1..n`: per seed, lbug's recursive operator cost about 28 ms at one
hop and 99 ms at two, against 8 and 18 ms for the chains, on a loaded machine.
The selection rules (order, seed exclusion, per-list limit, interleaving) live
in `src/shared/domain/expansion.rs`. Old and new `expand` returned identical hits for 912
seed sets on the live index, at hop and limit settings (1, 5), (1, 8) and
(2, 12). `EXPLAIN <query>` through `Connection::prepare` shows the plan.
`graph_expansion_does_not_read_the_text_of_chunks_it_does_not_return` pins
both halves in a child process of its own, because peak RSS is per process.
What remains is a fixed cost of about 35 MB per expansion, the same with
128-byte or 128 KiB chunks, and macOS malloc keeping fragmented pages after
each search's open and close. The pages are bounded: malloc held 120-128 MB
for 3.5 MB live from the 25th search to the 300th, and
`malloc_zone_pressure_relief` reclaims none of it. Keeping one store open
across searches is worse, not better: footprint rose from 150 to 211 MB over
300 searches, because the buffer pool keeps the pages it read.

**Graph expansion reads `pack.graph`, and the store is its fallback, not its
reference.** Both publish paths (`rhebok index` and `--compact`) write
`pack.graph` from `IndexReader::graph_for_pack` into the shadow directory, so it
publishes in the same rename as the records. It is keyed by row like
`pack.links` and `pack.used`; `graph::Reader::open` refuses a file over a
different row count, and `Pack::open` then ignores it with a warning. It is
optional: a pack without it sends tiers 2-4 back to `IndexReader::expand`, which is
why `needs_store` asks `Pack::has_graph`. Both sides order neighbours by the
position of the seed that reached them, then document id, then `ord`, and a
neighbour of several seeds keeps its best position, so the strongest match's
neighbours take the limited slots first. Documents are numbered in ascending id
order, so the pack's document number sorts as the store's document id does, and
both apply `src/shared/domain/expansion.rs`.
`the_pack_expands_to_exactly_what_the_store_expands_to` pins the two against
each other over every seed in its fixture, at five hop and limit settings.
Change the walk on one side and not the other and that test fails. On a clone
of the live index (595 documents, 20,691 chunks), quiet machine, median
whole-process `rhebok search` time over 20 interleaved runs fell from 99 to 56
ms at tier 2, 113 to 69 ms at tier 3 and 177 to 119 ms at tier 4, with
identical results; tier 1 stayed at 39 ms. `rhebok bench` opens a store of its own for its corpus
checks, because tier 4's retriever no longer has one.
