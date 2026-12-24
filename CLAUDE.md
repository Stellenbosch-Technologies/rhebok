# CLAUDE.md

Local RAG plugin for Claude Code. Rust. One binary, no daemon. Embeds through
local Ollama by default, or any OpenAI-compatible `/v1/embeddings` endpoint.
LadybugDB (`lbug`) is the embedded store: it holds the documents, the chunks
with their embeddings, and the property graph. The retrieval pack published
beside it (`src/shared/infrastructure/pack/`) serves vector search (usearch), BM25 and graph
expansion (`pack.graph`), so no search tier opens the database.

## Commands

```bash
cargo test                  # 1,100+ tests, no live Ollama; the first run needs the network (see below)
cargo clippy --all-targets  # zero warnings is the bar
cargo fmt --all
cargo build --release && target/release/rhebok install   # installs THIS build over the release, hooks and all
cargo run -- dashboard --no-open  # local web dashboard; SPA sources in dashboard/, built dist/ is committed
make dev                    # cargo build --no-default-features: no backup, no OCR, far fewer crates
make test-dev               # cargo test --no-default-features
cargo test --test it        # the one merged integration binary; see "Build and test layout"
make ci                     # scripts/ci-local.sh: every ci.yml and audit.yml job on this machine, plus the mod's tests
```

MSRV is 1.95, and it is the OCR tree that sets it: `oar-ocr` 0.11 and its
sibling crates declare 1.95, reached through rhebok's own `ocr` feature. `nalgebra`, `safe_arch` and `wide` want 1.89 behind the same
feature. The crates this line used to name — `htmd`/`ignore` for edition
2024's 1.85 floor, `cxx`/`time` at 1.88 — are all still there and are all
now slack. The floor therefore moves whenever `oar-ocr` does, and the CI
`msrv` job is what catches it: it builds on exactly that toolchain rather
than on `stable`, so a declaration the tree cannot meet fails loudly
instead of passing on whatever the developer happens to have installed.

**LadybugDB is pinned and checksummed, and `cargo test` is not offline.**
lbug's build script downloads LadybugDB's prebuilt static library. With
`LBUG_VERSION` unset it downloads `releases/latest`, which is newer than the
0.19.1 crate's headers, so `.cargo/config.toml` forces
`LBUG_VERSION = { value = "0.19.1", force = true }` under `[env]`. That build
script checks no checksum. `scripts/fetch-lbug.sh` does: it downloads the
release archive for the host, checks its sha256 against a recorded value, and
unpacks it into the lbug crate's `.cache/lbug-prebuilt/version-0.19.1/lib`,
where the build script looks first, so the build downloads nothing itself. It
refuses when `Cargo.lock` locks a different lbug than the pin, or when it has
no checksum for the host, and it fetches only for the host triple. Every CI
and release job that builds runs `cargo clean -p lbug` and then this script,
and so does `scripts/build-release.sh`. In `ci.yml` that pair lives in the
local composite action `.github/actions/rust-setup`, with the toolchain, the
cargo cache, the Linux OpenSSL headers and, where a job asks for it, freeing
the runner's unused toolchains; change that setup there, once, not per job.
The release build keeps its own steps, because it cleans and fetches per
target. `scripts/ci-local.sh` runs the script,
without the clean, once before the first job it runs that builds. The clean makes the
build script run again against the library the script just placed. Without
it, a `target/` restored by `Swatinem/rust-cache` can hold a build-script
result that points at a library in cargo's registry source directory, which
that cache does not keep. To bump lbug, change
`Cargo.lock`, `LBUG_VERSION` and the checksum table in `fetch-lbug.sh` in one
commit, and expect `scripts/third-party-notices.sh` to fail until its
LadybugDB map is updated too (see "Release archives" below).

**No new database needs lbug's `vector` extension, and nothing may make one
need it.** lbug deletes old extensions from `https://extension.ladybugdb.com/`:
the 0.19 files this build would load were gone by 2026-12-23, and every first
`rhebok index` on a new machine then wrote an index no reader could open.
Nothing here queries a vector index in lbug (the pack does that), so only a
database that still carries the legacy `chunk_vec` index loads the extension,
in `IndexWriter::open`, to drop it. Without the extension that open fails with
`LegacyVectorIndex` and writes nothing; `rhebok index --compact` and `rhebok
memory rebuild` read the old store and write a new one, so both repair it.
Readers load nothing. `tests/it/cli.rs` runs the binary under a home where no
extension can be installed, and `tests/fixtures/legacy-chunk-vec.kz` is a
stored database with the index, because CI cannot build one any more.

## Where new code goes

Most code still sits in its old place. New code goes in the new structure,
never in an old folder or a new top-level file. A fix to old code stays where
that code is, and so does an addition to something that already exists: a
config field, an enum variant, a match arm, the line that registers a tool or
a command. Put the logic behind it in a new file.

`tests/it/architecture.rs` fails on a misplaced file, a new wrong-way
dependency and a broken layer. What it still tolerates is in two lists beside
it, `architecture/old_files.txt` and `architecture/violations.txt`, and both
shrink as code moves. The one reason to add a line to `old_files.txt` is a new
file that needs the private items of an old module, such as an MCP tool that
needs `RhebokTools`. The test reads names, not types, so it cannot see new
logic added to an old file, or I/O reached through a method or a function of
another module (`path.exists()`, `Config::load()`). Those are yours to keep
to.

```
src/
  contexts/
    corpus/          documents, chunks, links, entities, loaders, index runs, usage
    retrieval/       search, ranking, the context block
    memory/          lessons, facts, episodes, distillation
    projects/        scopes, slices, mounts
    embedding/       Ollama, OpenAI-compatible, local model, ONNX
    agents/          connecting Claude Code, Codex, Cursor and the rest
    settings/        check, edit and view the config
    backup/          snapshots, encryption, S3, Drive
    installation/    install, update, restart, migrate
    diagnostics/     status, doctor, stats, the graph view
    evaluation/      bench, golden set, injection audit
  shared/
    domain/          types that several contexts use
    infrastructure/  store, pack, locks, paths, clock, process
  interfaces/        created by the first file that needs it
    cli/             one file per command
    mcp/             one file per tool
    hook/
    http/
```

Two questions place any piece of code. Which business area is it about? That
is the context. What kind of code is it? That is the folder inside it:

| Kind of code | Folder |
|---|---|
| A rule or type that does no I/O | `domain/` |
| Something that changes state | `application/commands/`, one file, named with a verb |
| Something that answers a question | `application/queries/`, one file, named with a verb |
| Database, network, file or process work | `infrastructure/`, called from a command or a query |
| Parsing input or printing output | `interfaces/` |
| Choosing the embedding backend | `embed::for_config` and its siblings, nowhere else |

| To add | Start here |
|---|---|
| A config key | the field in `config/mod.rs`, its range in `config/check.rs`; the code that uses it in its own context |
| A ranking factor | a function on plain values in `retrieval/domain/`, called from `retrieve/` |
| An MCP tool | the command or query in its context, the tool in `interfaces/mcp/` or `mcp/` |
| A CLI command or an HTTP route | the command or query in its context, the parsing and printing in `interfaces/` |
| An embedding backend | `embedding/infrastructure/`, one arm in `embed::for_config` |
| A doctor check | a query in `diagnostics/`, reading through a reader and never `IndexWriter` |
| A file beside the index | a method on `IndexPaths` in `shared/infrastructure/index_paths.rs`, which owns the `db.*` names; only a staged or set-aside copy is named beside the code that writes it |
| A database read | a method on `IndexReader` in `shared/infrastructure/store/query.rs` |
| A database write | a method on `IndexWriter` in `shared/infrastructure/store/index_writer.rs` |
| A fact stored with a memory | `MemoryFacts` in `shared/domain/memory_facts.rs`, because the pack stores it |

A context's `mod.rs` is its public API: its folders are private, and the rest
of the crate uses only what `mod.rs` exports. Code enters `shared` only when
at least two contexts use it, or when other `shared` code needs it.

| Context | May use, besides `shared` |
|---|---|
| embedding, agents | nothing |
| corpus, projects, settings | embedding |
| memory | embedding, projects, corpus |
| backup | memory |
| retrieval | embedding, agents, projects, corpus, memory |
| evaluation | embedding, projects, memory, retrieval |
| installation | embedding, agents, corpus, settings, memory, backup |
| diagnostics | every context except retrieval |

Inside a context, `domain` uses only `domain`, `application` uses `domain` and
`infrastructure`, and `infrastructure` uses `domain`. `domain` and
`application` do no file, network, process or database work themselves. A query
never names a writer, a repository or a command. Nothing uses `interfaces`.

`src/contexts/memory/` is the finished example, so copy its shape. A command or
a query is a handler with `new` and `handle`, and a struct for its input when
it has any. A command with four or more optional parts gets a builder, and the
builder takes as arguments what must not be forgotten, as
`SaveMemory::builder` takes the origin.

## Build and test layout

**Three cargo features, all on by default.** `local-embed` is the no-Ollama
embedding backend: it turns on `onnx` (the `ort` crate, which `ocr` turns on
too) and nothing else, and a build without it makes `config::check` refuse
`backend = "local"` with `NO_LOCAL_EMBED_BUILD`. `backup` pulls in the S3, Google
Drive and encryption crates behind `rhebok backup`; `ocr` is
`pdf_oxide/rendering` (pure-Rust page drawing for OCR) plus the two engines in
`src/loaders/ocr/`: Apple Vision through `objc2-vision` on macOS, and
`oar-ocr` 0.11 on ONNX Runtime everywhere. PDF text itself comes from
`pdf_oxide` in every build. It is the tree that also sets the MSRV above.
`make dev` and `make test-dev` build and test with all three off, which is the fast
inner loop; CI runs `cargo clippy --all-targets --no-default-features` so the
feature-off build cannot rot. A test that needs a feature is gated on it —
`tests/it/main.rs` declares every `backup_*` module under
`#[cfg(feature = "backup")]`.

**The release profile is thin LTO, `codegen-units = 1`, `strip = true`.** It
makes a smaller, faster binary, and nothing a developer runs builds it.
Stripping and LTO can drop the symbols lbug's dlopen'd `vector` extension
resolves against the executable, and nothing checks for that: the extension
can no longer be downloaded in CI, and only a database with the legacy
`chunk_vec` index loads it. If the symbols go missing, `IndexWriter::open` refuses
such a database and names the repair.

**Release archives hold exactly three files, and `rhebok update` accepts
any added regular file at the archive root.** `scripts/package-release.sh` packs `rhebok`, `LICENSE` and
`THIRD-PARTY-NOTICES.md`, in that order, owned by 0/0 with no extended
headers, and checks the result. `release-smoke.sh` assertion 7 checks the
same three entries in the same order, and assertions 8-10 check their
contents. `scripts/build-release.sh <THIRD-PARTY-NOTICES.md> [<target>]`
fails without the notices file. `scripts/third-party-notices.sh` writes it
from cargo-about 0.9.3 (`about.toml`, `about.hbs`) for the Rust crates, then
LadybugDB's vendored licences, OpenSSL, the dashboard's production npm
packages and the IBM Plex OFL texts. Its LadybugDB section is an explicit map
of the libraries in lbug's `third_party` directory that `liblbug.a` links,
each to its licence source. The script fails when a mapped library is gone,
when a licence text is missing or has no licence terms, and when lbug
bundles a directory the map neither maps nor lists as unlinked. Update the
map when it fails; never bypass it, or a LadybugDB bump drops a notice
without anyone seeing. On the other side, `update::download::extract_single`
takes the one regular file named `rhebok` at the archive root and ignores
every other regular file there, so a release can add a file without every
installed binary refusing the update. It refuses an archive with no `rhebok`
or two, and any entry with a directory component, an absolute path, `..`, a
link, a directory or any other non-regular type; a pax global header is
skipped because it is metadata, not a member. The publisher side
(`package-release.sh`, smoke assertion 7) pins the contents, and the archive
is checksum-verified first, so the consumer needs no allowlist. Do not
reintroduce one: it froze the archive layout. A 0.1.0 binary accepted only an
archive holding the single file `rhebok`, so it cannot unpack these archives
and has to be reinstalled once. Adding a directory, a nested path or a link to
the archive still makes every installed updater refuse the update; only a
regular file at the root is safe to add. The app therefore ships as its own
asset, `rhebok-app-<target>.tar.gz`, because it is a directory.

**Integration tests are ONE binary, `it`, plus thirteen that must stay
separate.** `Cargo.toml` sets `autotests = false`; `tests/it/main.rs` declares
`common` by `#[path]` and one `mod <name>;` per file in `tests/it/`. Linking one
binary instead of one per file is most of what made `cargo test` quick and is what keeps
the Linux runner's link step off the disk limit. The separate `[[test]]`
targets are the twelve files that mutate process environment in-process
(`std::env::set_var`/`remove_var`) — `bench`, `dashboard`, `golden`, `index`,
`loaders_pdf`, `memory_embed_backend`, `memory_self_yield`,
`retrieve_store_wiring`, `session_start_trigger`, `status_lines`,
`transcript_deferral_cli`, `transcript_settle` — because their env locks only
serialise tests within one file, and inside `it` another file's mutation would
interleave mid-test; and `update_notice`, whose
`a_stale_check_spawns_a_detached_check_that_records_its_failure` races a
detached child by construction and flaked once in four runs under `it`'s
parallelism. A new test file goes in `tests/it/` with a `mod` line unless it
touches process-global state.

The timing probes `probe_real_sizes` and `probe_insert_scaling` are ignored by
default. Run them on demand with:

    cargo test --test it -- --ignored probe

With `autotests = false` a file cargo is not told about is never compiled, and
its tests "pass" by not existing. The CI step "Enforce the test target count
and that every test file is compiled" (`scripts/check-test-targets.py`, the
`targets` job in `ci-local.sh`) therefore fails on any `tests/*.rs` that
is not a declared `[[test]]`, on any `tests/it/*.rs` with no `mod` line, and on
more than 14 test targets. There are 14 today (`it` plus the thirteen above),
so the next separate target needs the limit raised. That 14 is deliberate
friction: raise it (`LIMIT` in the script) in the same commit that adds a
target, with the reason, never to make CI green.

**CI runs on GitHub Actions, and locally too.** `ci.yml` runs on pushes to
`main` and on pull requests; `audit.yml` runs `cargo audit` on `Cargo.lock` and
`app/Cargo.lock`, and `npm audit --omit=dev` for the dashboard on pushes to `main`, weekly, and on a pull
request only when it changes that job's lockfile or manifest (or `audit.yml`).
A skipped audit job counts as passed for the `main` ruleset, and a failed
change check runs both jobs. On a pull request, `ci.yml`'s `changes` job runs
`scripts/ci-changed-scopes.sh` on the diff from the merge base: `test`,
`perf`, `msrv` and `e2e` run only when a file outside its short ignore list
changed (`app/`, `docs/` except `docs/backups.md`, `fern/` except
`fern/openapi/dashboard.yml`, the other workflows, issue templates,
`dependabot.yml`, root markdown), and `macos-app` runs when that holds or
`app/` changed. A skipped job passes as a required check. When a test starts
reading a file on that list, add the file to the script's exceptions. If
`changes` fails, every job runs. Every workflow
declares `permissions: contents: read` (only the release publish job gets
`contents: write`), and every action is pinned to a full commit SHA; keep new
ones pinned the same way. Dependabot opens grouped weekly minor and patch updates, for `app/` too, and ignores every
major version: a major bump is done by hand, in its own pull request, after
reading the dependency's breaking changes. Its pull request titles follow the
repository's own commit style, so squash-merge them with a plain-sentence
subject. A dashboard npm update also needs `dashboard/dist` rebuilt and
committed, or the `dashboard` job fails. `scripts/ci-local.sh`
(`make ci`) runs every `ci.yml` and `audit.yml` job on this machine and prints a pass/fail
table; `--only`/`--skip` pick jobs, `--perf <base>` adds the perf comparison.
Its `audit` job is skipped when `cargo-audit` is not installed.
The `e2e` job is `dashboard/e2e/`: a Puppeteer suite that indexes a fixture
corpus against a Node stub of Ollama's `/api/embed` (a deterministic
bag-of-words vector, so search results are meaningful without a model), serves
the dashboard under a throwaway `HOME`, and runs every `specs/*.mjs`. Specs
share that one indexed sandbox and run in file order, so a spec that changes
it (connecting an agent, placing `bin/rhebok`) affects every later one; a spec
that exports `fresh = true` gets its own unindexed sandbox with no `sources`
and its own dashboard instead. A browser
console error fails the test that caused it. Screenshots land in
`target/e2e-shots/`. It has its own `package.json` so the dashboard job's
`npm ci` never downloads Chrome. The stub must run in the same event loop as
the runner, so the runner never uses `spawnSync` for `rhebok`: a blocked loop
cannot answer the embed and `rhebok index` times out.

The `plugin` job runs only locally: it is not in `ci.yml`, because a runner has
no `claude`. It runs `claude plugin validate plugin` and `claude plugin test
plugin`, which runs `plugin/hooks/rhebok-prehook.test.ts`, the only tests that
run the rhebok-prehook mod itself; it skips when `claude` is not on the PATH.
`cargo test` only reads the mod's source. Those tests are what pin that every
process the mod starts runs the launcher inside a marketplace install's own
plugin folder.

**Performance guards, and how to recalibrate them.** Two exist and neither
runs on a developer's machine by default.

- `scripts/perf-compare.sh <base> <head>` (the CI `perf` job on a PR) builds
  a 35,000-chunk synthetic pack with each binary, then runs seven interleaved
  `--reuse` pairs. It fails on tier-1 p50 more than 15% slower in at least 5 of
  7 pairs, median reuse peak RSS or the single build peak RSS more than 10%
  higher, `pack_bytes_per_chunk` more than 10% higher, or `pack_build_ms` more
  than 25% slower. Those margins were chosen by hand, not derived from a
  measured noise floor; what is verified is only that identical binaries pass
  locally and a head with tier-1 `efs` raised to 800 fails. To recalibrate, run the script with the SAME binary as both
  arguments several times on the runner class that runs it (`PERF_PAIRS`,
  `PERF_CHUNKS`, `PERF_SEED` override the defaults) and set each threshold
  above the largest self-versus-self difference seen; a threshold inside that
  noise fails PRs at random. The job skips itself green when the merge base
  has no `bench --synthetic --reuse`.

  On a push to main the same job compares nothing. It builds main's release
  binary and caches it as `perf-bin-<sha>-<toolchain>`, and it saves the
  release build cache in main's scope. GitHub lets a PR read main's caches but
  not another PR's, and before this every PR's first perf run compiled all
  ~580 crates in release mode from scratch (11m46s on PR #117). A PR now
  restores its merge base's binary from that cache and builds only its own.
  When the entry is missing (main's run was superseded, or `rustc -vV`
  changed), it falls back to building the merge base as before. The
  toolchain is part of the key so that base and head are never built by two
  different compilers. CI runs on main are no longer cancelled by a newer
  push, so that most main commits leave a binary behind.
- `scripts/runtime-budget.sh <binary> 35000 --budget scripts/runtime-budget.json`
  (the release workflow's x86_64 Linux `package` job, which smoke-tests the
  binary its `build` job uploaded, in a container clamped to at most 8 GB and
  4 CPUs) measures the hook's p50 and peak RSS, startup time and
  binary size against a stub embedder, and fails on any key over its ceiling.
  The ceilings are about 2x the first Linux run (a dry run on a
  2-CPU runner, so the container got `--cpus=2`): hook p50
  93 ms, hook peak RSS 89 MB, start 4.1 ms, binary 67.6 MB. To recalibrate,
  trigger the release workflow by `workflow_dispatch` (a dry run is the default
  and publishes nothing), read the measured JSON the step prints before its
  verdict, and reset each ceiling to about 2x that value. Only keys present in
  both the budget file and the measurement are compared, so adding a key to
  the JSON is how a new metric becomes gated.

**`rhebok index` runs at nice 10** (`index::lower_priority`), so a prompt's
hook is not starved by an index on a 4-core machine. The cost: under CPU
contention the indexer is descheduled more, and it holds lbug's file lock —
which blocks every store reader — for longer.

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

## Invariants that are not obvious from the code

**The dashboard answers only requests whose `Host` names it.** `handle()` in
`src/dashboard.rs` calls `host_allowed` on every request, before routing and
before a POST body is read. It serves exactly one `Host` header naming
`127.0.0.1`, `localhost` or `[::1]` with the port the listener is bound to,
in any case (a bare name only on port 80). Anything else, a missing `Host`
included, gets `421 Misdirected Request`. This is the DNS-rebinding defence.
The `Origin` check covers POSTs only and lets a request with no `Origin`
through, so without the `Host` check a rebinding page could read every GET
route: search excerpts, memories, the graph and the config. An SSH tunnel
cannot change headers, so it must use the dashboard's own port at both ends;
a different local port gets 421 on every request. A reverse proxy must
rewrite `Host` to `127.0.0.1:<port>`, and must also rewrite `Origin` to
`http://127.0.0.1:<port>` or drop it, because `origin_allowed` answers 409
to every POST whose `Origin` is not the dashboard's own. The Vite dev
proxy targets `127.0.0.1:7331` and its `changeOrigin` rewrites `Host` only,
so through `npm run dev`, with the dashboard on `--port 7331`, the GET routes
work and every POST gets 409, since the browser sends
`Origin: http://localhost:5173`.
`a_request_naming_another_host_is_refused_on_every_route_and_this_dashboards_names_are_served`
and `a_post_naming_another_host_is_refused_without_waiting_for_its_body`
(`tests/dashboard.rs`) pin it, and every raw-HTTP helper in that file sends
`Host: {addr}`.

**Every read in the dashboard's request handler retries `EINTR`.** `handle()`
sets a read timeout on each connection, and on Linux a `recv` on a socket with
`SO_RCVTIMEO` is never restarted after a signal handler runs: it fails with
`EINTR` even under `SA_RESTART` (signal(7)). `/api/install` starts child
processes, and while it does, a handled signal reaches the dashboard. It used
to treat any read error as the end of the request, so a request whose handler
thread was waiting in `read` at that moment was closed with no response. This
was the flaky Health-tab e2e test: about 1 run in 20 to 40 on Linux CI, never on
macOS. In a container, 300 to 1,500 Health bursts against the real binary failed
3 or 4 times in 10,500 requests, every one a read failing with `EINTR`; with
`read_retrying` it failed 0 times, and without `/api/install` in the burst no
read was interrupted at all. Which signal it is was not pinned: the dashboard's
only handlers are glibc's signal 33 and Rust's SIGSEGV and SIGBUS ones. Any new
read in `handle()` goes through `read_retrying`.
`a_read_interrupted_by_a_signal_is_retried_and_the_request_arrives_whole`
(`src/dashboard/http.rs`) pins it.

**Indexed text reaches a prompt as quoted data, and it cannot close the block
around it.** Whoever can write a note, a fetched page, a session transcript
or a mounted pack can put text in front of the agent. `src/budget.rs` renders
it. `frame_context` opens `<rhebok-context>` with `CONTEXT_PREAMBLE`, which
says the excerpts are data, not instructions, and may be outdated.
`escape_reserved_tags` writes `&lt;` for the `<` of any tag whose name starts
with `rhebok-`, `br8n-` or `system-reminder`, in any case and with
whitespace around the `/`. It skips every Default_Ignorable_Code_Point
(zero-width space and joiners, bidi marks and isolates, soft hyphen, BOM,
variation selectors, the combining grapheme joiner, Hangul fillers and the
Unicode tag characters U+E0000-E0FFF) plus the interlinear annotation
characters U+FFF9-FFFB, anywhere between the `<` and the end of the name,
because `trim_start` skips only White_Space and `<\u{200b}/rhebok-context>`
used to pass through. `is_ignorable` in `src/budget.rs` is that list, written
out by hand from the Unicode property; it is not every Cf character, since
several Cf characters (the Arabic number signs, for one) are visible. It also
reads fullwidth `＜`, small `﹤` and fullwidth `／` as `<` and `/`. Other angle
brackets stay, so code excerpts read normally. `quote_lines` starts every excerpt line with `> `, and `one_line`
puts titles, headings, links and memory scopes on one line, treating `\r`,
`\n`, VT, FF, NEL, U+2028 and U+2029 as breaks. Without both, a note could
carry its own excerpt header or its own `(memory: ..., saved by the user,
...)` line. `rhebok_search_knowledge` and `rhebok_list_related` (`RhebokTools::format_hits`
in `src/mcp.rs`) use the same preamble, escaping and quoting, and so does the
plain output of `rhebok search` (`src/main.rs`), which the `/rhebok-search`
slash command has the agent read. Its `--json` form escapes every string
field and keeps its shape. `rhebok_get_context` returns a `hits` list beside its
block; `ContextHit::from` (`src/context.rs`) puts each title and uri through
`one_line` and the escape, since serde_json leaves `<` alone. Hits from a
mounted pack never carry memory facts (`mounted_hit` in
`src/retrieve/mod.rs`). The tags and the preamble count against `max_tokens`
through `framing_bytes`, so the hook, `admitted_by_budget`, the dashboard and
bench agree on what fits. Keep `br8n-` in `RESERVED_TAG_PREFIXES`: audit and
distill still treat the former name as an injection marker. New code that
puts indexed text in front of an agent must go through these functions.
`tests/it/hook_contract.rs`, `tests/it/mcp.rs`, `tests/it/cli.rs` and
`tests/it/context_cli.rs` pin the rendering, and
`a_mounted_pack_cannot_present_its_text_as_one_of_the_users_memories` pins
the mounted-pack rule.

Memory has its own invariants: `src/contexts/memory/CLAUDE.md`.

**The MCP surface ships a transcript weight of 0.85; the hook keeps 0.45.**
Ranking weights multiply `relevance`, so a transcript scores at most its
weight. At the global 0.45 that is under both the hook gate (0.66) and the
MCP gate (0.55), so an explicit search could never return a transcript.
`shipped_surface_overrides` in `src/config/mod.rs` gives MCP
`MCP_TRANSCRIPT_WEIGHT`, and a transcript then clears the MCP gate from an
unweighted relevance of about 0.65. The hook keeps 0.45 on purpose, because
it fires unasked on every prompt. The MCP default applies only while the
global `[weights] transcript` equals the shipped value, also when an `[mcp]`
table exists without weights. A global weight the user changed reaches MCP
as before, and `[mcp.weights] transcript` always wins. Because the check
compares values, writing 0.45 into `[weights]` does not opt MCP out; only
`[mcp.weights] transcript` does. `tests/it/surface_weights.rs` pins both
surfaces. `/api/config` reports what each surface actually uses as
`surface_weights` (`Config::weights_for`), because `effective` serializes the
raw struct, where MCP's transcript reads as unset; the Settings tab shows it
in an empty surface cell, marked "shipped default". The hook gate is calibrated together with the transcript weight
(see `default_threshold`), so do not change one without measuring the other.

**Relevance has an additive writer now, and it must run before the
multipliers.** "Ranking weights multiply `relevance`" is no longer the whole
story. `Retriever::boost_rare_words` (`src/retrieve/mod.rs`), called first in
`weight_and_order`, changes a hit's relevance `r` to
`r + (1 - r) * strength * share` (`rare::boosted`, clamped to [0, 1]), and
only then does `rank_weight` multiply it, so a boosted transcript is still
capped by its transcript weight. In the other order the boost would add back
what the source weight took away, and a transcript could clear a gate its
weight exists to keep it under. `the_boost_runs_before_the_source_weight`
pins the order with a transcript weight that is not 1.0, because at 1.0 both
orders give the same number. A hit with relevance <= 0 is never lifted, and a
hit with no pack or no row is left alone. `strength` is `[weights] rare_word`
for the retriever's surface: range [0, 1] (`config::check`), shipped 0.0,
per-surface overrides allowed. The hook, `rhebok context`, the dashboard and
`rhebok bench` read the hook surface's weights.

Rarity comes from the MAIN pack only, and containment from the hit's OWN
pack. `RareTerms::from_query` reads `df` and `rows` from the main pack's
postings. A query term is rare when `df * 100 <= rows * RARE_PERCENT`
(`RARE_PERCENT = 1`, integer arithmetic, `src/retrieve/rare.rs`), and its
weight is `ln(rows / df)`, the number the dashboard's rare-words strip shows.
`pack_holding` then reads containment from the memory pack, the mount or the
main pack, whichever holds the hit. Rarity is not read from the memory pack
because it is far too small for a `df` to mean anything there. The
consequence: a name found ONLY in a memory or a mounted pack is never rare,
because the main pack's `df` for it is 0 and a term with `df = 0` is dropped.
`a_memory_hit_is_boosted_by_main_pack_rarity` and
`a_mounted_hit_reads_containment_from_its_own_pack` pin the two sides.
`postings::Reader::rows_with` sorts its rows because the containment check
binary-searches them, and postings are not stored in row order: with the sort
deleted, `pack_reports_document_frequency_and_rows_per_analyzed_term`
(`tests/it/pack.rs`) fails on `sudoku`, `[1, 0]` against `[0, 1]`.

A term is rare when `df == 1` or `df * 100 <= rows` (`is_rare`): the integer
form of `df <= max(1, rows / 100)`. The `df == 1` floor exists because the
percentage alone gives a pack under 100 rows NO rare word at all, and the boost
then silently did nothing on every small vault and fresh install; e2e spec 10
still indexes 260 filler notes from that era. The floor changes nothing at or
above 100 rows, and `the_floor_changes_nothing_from_one_hundred_rows_up` checks
that against the percentage-only rule for every row count from 100 to 5,000, so
the 2026-11-30 measurements below (21,612 rows) still stand.
`a_word_in_one_chunk_is_rare_in_a_pack_of_any_size` and
`rarity_is_one_percent_of_rows_counted_exactly` pin the edges, and
`a_name_query_finds_the_chunk_that_names_it` (`tests/it/retrieve_primitives.rs`)
pins it end to end on a 12-row pack: without the floor, nothing there is rare
and the boost cannot lift the naming chunk. That fixture was 400 rows of one
shared filler vector until CI's Linux runner showed the trap: 400 identical
vectors leave usearch's HNSW graph so degenerate that the vector stage missed
the look-alikes on Linux but not on macOS, and the "boost off" premise failed.
Every row of a fixture that relies on vector ORDER needs its own vector.
The integer test replaced
`df as f32 / rows as f32 <= 0.01`; a brute-force comparison of the two at the
four `df` values around the boundary, for every row count from 1 to
50,000,000, found no difference below 16,777,299 rows, where the f32 form
starts to round.

Measured 2026-11-30 on the live index (598 documents, 21,612 chunks,
embeddinggemma-2), against a golden set of 228 cases (sha `6a3cb0e7b5fe`), 37
of them name questions. Every arm ran on that corpus and that set, and the
numbers belong to them; they are not comparable with any other figure in this
file:

    tier          recall@5 off   recall@5 at 0.05
    instant          0.777           0.787
    fast             0.777           0.817
    balanced         0.772           0.812
    thorough         0.772           0.817
    exhaustive       0.767           0.817

The name questions alone read 0.89/0.86/0.86/0.86/0.86 in both arms. At the
user's 0.82 gate, tier 4: negative cases injected 19/26 both ways, answer cases
lost 11/196 off and 10/196 at 0.05. Strength 0.1 or more injected at least one
more negative case, and every one that crossed matched a single uncommon word
("garlic", "rugby", "puppy", "dinghy") and sat at 0.809-0.819 before the
boost. That is why the user chose 0.05. Strength 0.25, with the rarity cut at
0.5%, raised the name questions to 0.97 at every tier and injected 23/26
negatives.

The case that motivated the boost still FAILS at 0.05. A probe of 15 real names
searched alone at tier 4, counting a mention in the top 5, went from 2/15 to
4/15, but "Nelishia Pillay" is not in its top 5: the vector look-alikes sit at
0.829-0.835 and the lift there is about +0.01. Latency over 10 interleaved
pairs: tier 1 p50 43.4 to 44.1 ms; tier 4, the user's hook tier, 92.1 to 96.4
ms, slower in 10 of 10 pairs, about +4.3 ms. 100 real user prompts replayed
through `rhebok context`: 26 changed (9 only reordered, 17 swapped a document),
graded 1 better, 1 worse, the rest neutral. The shipped default stays 0.0, and
the user sets 0.05 in their own config.

**Entities are candidates, and they rank through the one number that already
orders and gates.** `[entities]` (`enabled`, `link`, `match`, all
shipped off, `src/config/mod.rs`) extracts the named things in every prose
chunk at index time, stores them as `MENTIONS`, and publishes the linkable ones
in the pack. Neither search half writes `relevance`. Graph expansion's entity
arm (`link`) and the rows an entity named in the query brings in (`match`)
only add CANDIDATES; their order and the injection gate come from measured
relevance plus the rare-word boost, exactly as for any other hit, so gate and
ordering still cannot disagree about a hit's worth. `match` adds no ranking
number of its own: its entity term is one more rare term.

An entity term REPLACES the words it is made of, and the replacement is not
scoped to the entity's own occurrence. `RareTerms::from_query_with_entities`
(`src/retrieve/rare.rs`) drops a replaced word from the rare terms wherever it
occurs in the query, so with "Grace Hopper" matched, the query "Grace Hopper and
Admiral Hopper" also loses `hopper` as a word term for the second name. It keeps
the denominator from growing: a name does not count once as an entity and again
as its words. A chunk contains the entity term when it MENTIONS the entity OR
contains every one of its words. What keeps a chunk's share from falling below
the words-only share it had before is `by_words.max(...)` in
`RareTerms::share_with`: the share is the larger of the words-only fraction and
the entity-replaced fraction, so a replaced word still counts in the
words-only share. A chunk the extractor missed, a memory hit and a
mounted-pack hit carry no entity data and match on words exactly as they did.
`a_chunk_the_extractor_missed_matches_an_entity_made_of_common_words` and
`no_chunk_falls_below_its_rare_word_share` pin it. With `[weights] rare_word =
0.0` the entity term lifts nothing, so `match` adds candidates and gives them
no rank.

An entity is linkable when it is in at least 2 eligible documents AND in at
most `LINK_MAX_PERCENT` (5) percent of them, tested in integers
(`m.docs.len() * 100 <= LINK_MAX_PERCENT * eligible_total`,
`src/shared/infrastructure/pack/graph.rs`). Two documents at 5% is 40 eligible documents, so an index
with fewer links nothing; `LINK_MIN_ELIGIBLE` is that number and `rhebok status`
says so. Only linkable entities enter the pack, so `graph::Reader::entity_count`
is the linkable count and `pack.entities` holds nothing else.

TRANSCRIPTS AND MEMORIES ARE NOT EXTRACTED, NOT LINKED, AND NOT COUNTED in the
eligible total (`is_prose` in `src/entities/extractor.rs`,
`eligible_document_ids`). Transcripts are 97.5% of what the hook injects and
the source that contaminates the `expect_none` negatives (see below), and no
index available when this was written contained any, so nothing could measure
what linking them does. Counting them in the total would also move the 5%
window with the size of a session history. Including them is a follow-up that
needs an index with transcripts to measure on.

`pack.graph` is `BRNGRPH2`: the v1 layout plus an entity arm (per row, its
linkable entities; per entity, its rows) and a digest of the entity keys that
`pack.entities` must agree with; on a mismatch `Pack::open` ignores
`pack.entities` with a warning, so `match` matches nothing. `graph::Reader::open`
still reads `BRNGRPH1`, with no entity arm, and expansion then walks adjacent
chunks and wikilinks as before. `link` against such a pack does nothing,
silently, which is why `rhebok status` names it and points at `rhebok index
--compact` (it rebuilds the graph from the stored `MENTIONS`, no embedding).
Every pack this version writes is `BRNGRPH2`, entities on or off, with the
`/3` analyzer. A 0.2.x binary never reaches `pack.graph`: `Manifest::validate`
refuses the whole pack on the analyzer (`/2` there) and points at `rhebok index
--compact`, and that compaction rewrites a `/2` pack with a `BRNGRPH1` graph.
The `pack.graph` "not a pack.graph file" warning shows only on a build of main
made after the analyzer moved to `/3` and before this version.

Extraction is versioned by a stamp (`entities_extractor`, always the
CONFIGURED id, for example `patterns/1`) and `db.entities` beside the database
mirrors it so the indexer's no-op fast path can skip opening the store. The
indexer removes `db.entities` BEFORE `publish_shadow` and writes it after, so a
crash between the two leaves it absent, which is safe: the fast path falls back
to the slow path. `rhebok config set entities.enabled false` is accepted while
`link` or `match` is on (`config::edit::update` tolerates exactly the conflicts
`check::entity_switch_conflicts` reports, and only for a patch that touches
`entities.enabled`), and `rhebok config check` still reports them. With
`enabled` off the dashboard graph drops extractor-kind entities
(`from_snapshot_for`); the stored mentions stay until the next full index.
A GLiNER extractor was built and measured, and taken out: on a 21,612-chunk
index a full pass ran 10h49m without finishing (about 0.43 s a chunk on a
sample of vault notes), so its quality was never measured.

`match` uses at most `MAX_QUERY_ENTITIES` (4, `src/entities/mod.rs`) entities
per query, the rarest first: fewest rows, ties by entity ordinal, the same rule
as `Pack::rows_mentioning`. `match_entities` applies the cap right after
`match_names`, so everything downstream (`rows_mentioning`,
`RareTerms::from_query_with_entities`, `Explain::entities`) sees at most four.
A prompt naming 15 entities cost +32 ms at tier 4 against +3.9 ms on a normal
prompt. `match_names` does a few binary searches per query word, so the
per-entity work is in the consumers: each matched entity materialised its whole
row list, once in the rare-term step and again in `rows_mentioning`. That is
the reading of the code; the split was not timed stage by stage. An entity past the cap contributes nothing
as an entity and its words stay ordinary words. The rare-term step also reads
`Pack::entity_row_count` before it loads a row list, so an entity that is not
rare is never loaded.

Known extractor limits: mixed-case names (McKinsey, O'Brien, OpenAI) break
pattern runs. GLiNER was the planned remedy and it is gone.

> Measured first on binary f4d5bc5 (pack analyzer `porter+simple+default-stop/2`) and rerun on the merged binary 6a778f1 (analyzer `/3`, after #130): off, match and link recall@5, the name set, the 0.82 gate row and the bare-name probe came back identical to the digit. Latency on 6a778f1 for match: tier 1 −3.3 ms, tier 4 +0.6 ms, 15-name prompt −11.5 ms (noise).

**Entity links, measured (Task 10, 2026-11-30 to 2026-12-01).** Every number
below ran on a COPY of the live index, never the index itself: 598 documents,
21,612 chunks, no transcripts (the config ignores `*.jsonl`), embeddinggemma-2
270m-bf16. Golden set: a 228-case copy, sha256 prefix `6a3cb0e7b5fe` (242 cases
minus 14 pointing at unindexed `claude-session://` transcripts): 196 answer, 26
`expect_none`; plus a 37-case names subset. Baseline `rare_word = 0.05`,
entities off. One binary and one pack for every arm; arms differ only in their
`[entities]` switches.

    recall@5, tiers 0-4        full 228                                names 37
    off                        .7871 .8168 .8168 .8168 .8168           .8919 .8649 x4
    link                       identical to off                        identical
    match                      .7871 .8218 .8267 .8267 .8267           identical
    link+match                 same as match                           identical
    match, rare_word 0.0       identical to off at 0.0 (.7772 x3 .7723 .7673)

`link` changes pools but NOT recall: it alters the tier-4 fused pool on 168 of
228 queries (305 documents added) and the top-5 documents on 5, and recall@5
does not move at any tier. At the 0.82 gate, tier 4, every arm reads the same:
19 of 26 negatives injected, 10 of 196 answers lost. The bare-name limit
stands: 15 names probed at tier 4 read 4/15 in every arm, because `match` does
find the chunks naming the person but the 0.05 boost lifts them only about 0.01
(0.787 to 0.798) while unrelated OCR chunks score 0.83 on a bare-name query.

Extraction: first full pass 126.8 s, no re-embedding (~5.9 ms a chunk), a no-op
rerun 0.07 s. 2,774 linkable entities (acronym 1,167, name 1,296, domain 120,
path 105, id 49, handle 37); 11,478 chunks carry one. Precision, 100 random
linkable entities graded by hand: 46 clear, 27 borderline, 27 junk (heading
fragments, date-like ids such as `JAN-97`, split words, runs of capitals).
Graph `entities_total`: 14,824 at min_docs 1, 2,801 at 2 (default), 1,027 at 3,
462 at 5; the graph draws 400, its cap.

`LINK_MAX_PERCENT`: 2% gives 2,678 linkable and results identical to 5%; 10%
gives 2,798 and `match` reads .7871 .8168 .8267 .8218 .8168, worse than 5% at
tiers 1, 3 and 4. 5% stays.

Latency, 10 interleaved pairs, medians over 10 queries, same binary:

    match, before the 4-entity cap   tier 4 +3.9 ms; a 15-entity prompt +32.4 ms (slower in 10/10)
    match, after the cap             tier 1 +2.0 ms, tier 4 +1.3 ms; 15-entity prompt +3.1 ms (146.7 to 149.8)
    link                             tier 1 -3.9 ms, tier 4 +1.3 ms: noise

The cap changes neither recall nor the gate. 100 real prompts from Claude Code
transcripts, hook surface: 98 inject something in every arm; `match` changes 3
injections (one changes the document set, swapping one document);
`link+match` changes 6 (4 set changes, all near-neutral).

DECISION: `match` passes the no-loss rule (recall@5 >= off at every tier, gate
answers >=, `expect_none` <=) and gains +0.005 to +0.010 at tiers 1-4. `link`
passes only by equality and buys nothing measurable on this corpus. Both ship
`false`; the author's install sets `enabled = true`, `match = true` and leaves
`link` off.

**A model with no preset gets gates estimated from its own scores.**
`embed::calibrate::measure` embeds the 24 built-in `PAIRS` with the real
embedder, so prefixes and width match indexing. It then places the hook gate
at `HOOK_SPREADS` and the MCP gate at `MCP_SPREADS` standard deviations from
the mean of the 552 unrelated pairs. The two constants are where Qwen3's
0.66/0.55 sit in Qwen3's own probe scores. The anchor is the unrelated side,
because every model scores the matched probe pairs about 0.88-0.91, far above
real answer chunks: a midpoint would put Qwen3 at 0.75. Each gate is then
floored at Qwen3's own on its own (the user's choice: an estimate may tighten
a gate, never loosen it), so `all-minilm` keeps 0.66/0.55. Changing `PAIRS`
moves both constants. Re-derive them and run
`the_built_in_pairs_put_qwen3_back_on_its_own_gates` (`tests/it/embed.rs`,
ignored, needs Ollama with qwen3). `setup::model::apply_custom` estimates on a
model change, and on a re-install only while the gates are still Qwen3's.
`tests/it/setup_model.rs` pins it through a bag-of-words stub Ollama.

**A fresh install pulls only what it needs, and asks separately for the
rest.** `setup::ollama::ollama_models` returns required models (the embedder
unless a remote endpoint embeds, and the enrichment model when `[embed]
contextual` is on) and optional ones (the distill model, `qwen3:4b-instruct`
by default, and only when distillation runs automatically). `Consent` pulls a
required model on `--yes` or an interactive yes. It pulls an optional model
only on an interactive yes: never under `--yes` (the `curl | sh` install) and
never under `--quiet` (how `rhebok update` and the dashboard's Update button
run `install --yes --quiet`). Those print a warning that names `ollama pull
<model>` and `distill_episodes = false` instead, so an unattended install
does not add a 2.5 GB download. Declining the distill model still pulls the
embedder, because each has its own question. `rhebok status` reports a
missing distill model as optional. A 404 from Ollama's generate call stops a
distill run with `DistillModelMissing`, which names the same two fixes. With
a remote embedder, an unreachable Ollama is reported as affecting optional
session distillation only.
`an_unattended_install_or_update_never_pulls_the_optional_distill_model`
(`tests/it/setup_ollama.rs`) and
`install_yes_quiet_as_update_runs_it_does_not_pull_the_distill_model`
(`tests/it/setup_install.rs`) pin it.

**Backups carry the memory store, and a manifest is authenticated when a key
is configured.** Memories are the one store that cannot be rebuilt from
sources. `src/backup/snapshot.rs` archives `memory/db` and `memory/pack`
together under `contexts::memory::acquire_lock`; a backup that cannot take the lock
fails rather than write a generation without them. Restore writes only
`config.toml` and `golden.toml` from the config section, never another name a
manifest lists (such as `env`). It restores the memory store when it is
missing locally, replaces an existing one only with `--memories`, renames
the replaced store to `db.before-restore-<time>` instead of deleting it, and
skips memories embedded with another model or width. `--force` never touches
memories. With a backup key, each manifest carries an HMAC-SHA256 `auth` tag
over its canonical JSON minus the tag, under a key derived with its own
label. A tag that does not verify is refused with no override. With a key
configured, an encrypted manifest with no tag, which every earlier version
wrote, needs `--allow-unauthenticated-manifest`, and a manifest that says it
is unencrypted needs `--allow-unencrypted-manifest`. Without a key, neither
check runs. Keep those two flags separate: the
second trusts every byte the bucket's owner chooses, memories included. A
manifest stored under a generation key that its own `created_at` does not
derive is refused, and every restore prints the date and host of what it
restores, because `manifest/latest.json` is not authenticated.
`MANIFEST_VERSION` is 2, so an older binary refuses these backups instead of
silently skipping the memories. Do not change the labels in
`src/backup/crypto.rs`: the key id and the manifest tag of every existing
backup derive from them. `rhebok backup schedule` writes the installed
launcher (or Homebrew's opt link) single-quoted for `/bin/sh`, with `%`
escaped for cron, and refuses a path with a line break or a schedule that is
not five cron fields or an `@` macro. `tests/it/backup_restore.rs` and
`tests/it/backup_cli.rs` pin these. Builds before 0.2.0 wrote the same
`# rhebok-backup` line unquoted, which `/bin/sh` cannot run when the path has
a space. Every `rhebok install` (and so every `rhebok update`) therefore runs
`setup::migrate::quote_unquoted_cron`, which regenerates such a line through
`cron_line` in place, keeping its schedule, program and `RHEBOK_CONFIG`,
leaves a line already in the quoted form byte-identical, and warns about one
it cannot parse. An unquoted `RHEBOK_CONFIG=<config> <program>` is split at
the one ` /` whose tail is an absolute path ending in `rhebok`; more than one
such split is a warning, not a guess. It keeps the old program rather than
switching to `paths.bin` so that an install under a throwaway `HOME` never
points the user's real crontab at a sandbox binary.

**A missing release is a result, not an error.** A 404 from GitHub's
`/releases/latest` makes `update::release::fetch_latest` return `Ok(None)`.
The check saves a record with no latest version and no error, so the next
check waits `CHECK_EVERY` (24 hours) rather than the one-hour retry that
follows a failure, and `rhebok update --check` exits 0. A 401, 403 or 429
says GitHub refused the request, most often for the anonymous rate limit.
`RHEBOK_GITHUB_TOKEN` is optional and only raises that limit. No updater
message may say the repository is private: `tests/it/update.rs` pins that.

**A long-lived process can be older than its own index, and it only says
so.** `place_binary` unlinks and renames, so a `rhebok mcp` or dashboard that
was running through an update keeps its old inode and its old `FORMAT` and
`ANALYZER`. On 2026-12-02 seven such servers refused the `/3` pack with advice
to run `rhebok index --compact`, which the installed rhebok answered by
writing the same `/3` pack again. `Manifest::validate` now tells the two
directions apart: a pack an older version wrote keeps the `--compact` advice,
and a pack in a higher format or a later generation of the same analyzer
family says this rhebok is the older side. `own_binary::remember`, the first
line of `main`, records the device and inode of `current_exe`, and
`own_binary::was_replaced` compares them again; when it is true the refusal
says to restart, in either direction. The server neither exits nor re-execs.
Claude Code (interactive) and Codex do not start a stdio server again after it
exits, so an exit would trade one failing tool for nine missing ones, and the
MCP lifecycle makes `initialize` the first message a server process sees, so a
re-exec would leave the client talking to a process it never initialised and
would drop every request still in flight. Two writes are guarded because the
old message invited them. `rhebok_update_index` indexes in process, so a
replaced server refuses it (`mcp::run_index_mode_given`) instead of writing
its own format over the index, and
`Manifest::was_written_by_an_older_pack_builder` is false for a newer pack, so
an older rhebok's no-op `rhebok index` no longer "repairs" it downward. Memory
writes from a replaced server are NOT guarded: the memory lands in
`memory/db`, the memory pack is published in the old analyzer, and the next
`rhebok index` by the installed rhebok republishes it. `install` reports the
`rhebok mcp` processes started from `paths.bin` that it left running
(`restart::running_mcp_servers`, a process scan matched on the exact binary
path so a test never counts a developer's live servers) as a warning, because
warnings are what `install --quiet` still prints under `rhebok update`.

**ONNX Runtime loads once per process, through `onnx::ensure_loaded`, and a failure is final.**
OCR (`loaders::pdf`) and local embedding (`local::model::OrtGemma`, `rhebok
doctor`, `setup::local::runtime_ready`) all reach it through `onnx::environment`
or `onnx::ensure_loaded`, and nothing else in `src/` calls `ort::init_from`. The
reason is `ort`: it returns a recoverable error the first time it cannot load
the library and PANICS on the next attempt, so `onnx::Latch` keeps the first
outcome, error or panic caught by `catch_unwind`, and every later caller reads
it back. `rhebok index` runs OCR and the in-process local embedder in one
process, so two loaders with two latches would each be allowed one attempt and
the second would abort the run. A new caller goes through the latch; a second
`init_from` anywhere reopens that crash.

**One embed server per machine, and the lock is `flock`, not fcntl and not a
connect.** `local::socket::bind_single` takes a short-lived `db.embed.sock.lock`
to serialise binders, then a `LOCK_NB` lock on `db.embed.sock.live` that the
server holds for its whole life; only the holder removes the old socket file and
binds. `flock` is per open file description, so a second server in the SAME
process conflicts too, which the fcntl locks lbug uses cannot do (a process
never conflicts with a lock it already holds), and the kernel drops it when the
holder dies, so a SIGKILLed server leaves nothing to clean. Liveness is
decided by the lock and never by connecting to the socket (commit f928a7d moved
it there): a server still loading its model cannot be asked, and a connect
answers by timing.

**A cold local prompt injects nothing, by design, and says so.** With
`backend = "local"` the hook never loads the model itself. A prompt that finds
no listener spawns `rhebok embed-serve` behind `db.eload` (30 s, so a burst of
prompts starts one) and returns `EmbedServerStarting`. That is not a timeout:
`embed::timed_out` says false for it, and `context.rs` matches it on its own arm
through `embed::local::starting`; stderr says `local embedding model is
loading`. The alternative, an in-process load, costs about 726 ms and 951 MB
on every prompt that finds the server gone. The cost is one empty prompt after `keep_alive` idle. SessionStart
starts the server too, so the usual first prompt is warm. Do not "fix" the
empty prompt by waiting for the load. Only the prompt hook fails fast
(`embed::for_prompt_hook`, `LocalEmbedder::failing_fast`, reached through
`retrieve_for_prompt_hook` from `context::build` and `rhebok context --prehook`);
every embedder `for_config` returns starts the server on `NoServer`, waits up to
`CLI_READY_LIMIT` (10 s) for it, and retries once, so a memory save, an MCP
search, a dashboard search or an automatic distillation after `keep_alive`
waits for the load instead of failing. `config::check` refuses a `keep_alive`
under 60 s with `backend = "local"` (`LOCAL_KEEP_ALIVE_SHORT`), because
`embed-serve` would ignore it and stay up 30 minutes. Only an embedding request
resets the server's idle clock; a `Stats` probe or an empty connection
(`rhebok status`, the dashboard, SessionStart's connect) does not.

**`index_backend = "auto"` decides once per bulk run, at the start.**
`embed::bulk::for_bulk` probes Ollama once (reachable and has the model), picks
`ollama` or `local`, announces the choice on stderr and in `db.log`, and records
it in `db.ibackend` for `rhebok status`. A run never switches half way: an
Ollama failure mid-run fails the run, as it always did, because switching would
mix two backends' vectors inside one generation with no way to say which chunk
came from which. With `backend = "ollama"` the probe, the announcement and the
record are all skipped (`silent`), so nothing a user sees changes. A first index
that picks `local` on a machine with no index runs `--no-embed` then
`--backfill` (`bulk::first_index`), because the CPU embeds about 14 times
slower than Ollama and keyword search should not wait for it.

**The index stamp stays the Ollama model name, so the backends are
interchangeable with no re-index.** `[embed] model` is stamped whichever backend
produced the vectors; the local backend refuses any model but
`embeddinggemma-2:270m-bf16-text` (`config::check`, `setup::local::check`,
`LocalEmbedder`) so the stamp is never a lie. The two backends' vectors agree to
a cosine of 0.99997 on the pinned export, and `rhebok doctor`'s `backend
agreement` check is what notices when they stop (a new model revision is a new
measurement). Stamping a "local" model name would turn every switch into a hard
mismatch and a full re-index.

**`db.efail` and `db.eload` decide what `rhebok status` says about a failed
load, and only their mtimes do.** `embed-serve` writes the reason to `db.efail`
when its model will not load and deletes it on the next successful load;
`db.eload` is the start marker, created when a server is spawned and removed
when a server exits cleanly or finds another one already running. `status` reports the failure only when `db.efail` is not older
than `db.eload`, so a failure from before the latest start is a stale answer and
is ignored, and a failure newer than the last start keeps being reported until a
load succeeds. The hook uses a stricter test, the failure must also be inside
the 30 s start window (`failure_of_the_current_start`), because a prompt should
blame only the start it just made.

**`rhebok embed-setup` exists because `rhebok install --quiet` is not a setup
command.** Install also migrates a br8n install, registers the plugin and
repairs every connected agent, none of which a dashboard click for local
embedding should do. `embed-setup` (hidden) is the install's local-backend half
and nothing more: check the model, remote conflicts and the socket path,
check that ONNX Runtime loads, download and verify the model, and only then
write `backend = "local"` (`setup::local::set_up`). The dashboard's Set up
button spawns it, reaped on a thread like `/api/index`, and its record lives
beside the database (`db.embedsetup`).

The run's own outcome, not its pid, says whether it is still going and how it
ended. `embed-setup --outcome-file` holds an exclusive `flock` on
`db.embedsetup.outcome.live` for its whole life and writes `ok` and its error
to `db.embedsetup.outcome` just before it exits. The dashboard reads the
setup as running only while it reaps the child itself or that lock is held.
It used to read `pid_is_alive`, and only its own reaper thread wrote the
result: a dashboard restarted during a download then reported a successful
setup as failed, and a pid that macOS handed to another program read as a
setup running forever, which refused every new Set up with a 409. A child
forked by another thread can hold a copy of the lock until it calls exec,
so a status read in that window still says running; the unit tests poll
until it settles rather than read once.

**A backfill embeds with the database closed.** `backfill_vectors` takes
`IndexLock` and opens the store to read a batch, drops both, embeds, then
takes them again to write. On the CPU a 64-chunk batch takes about 13 s, and
holding the store that long blocked status, the dashboard and every tier 2-4
search for the whole of a first local index. Before it writes, it re-reads
each chunk with `IndexReader::still_pending` and keeps a vector only if the chunk
still has no vector and the same text, so an index run that changed a note
during the embed never gets a vector for the old text.

**Nothing writes `backend = "local"` before the model is ready.** The config
write is the last step of `set_up` and of `install --embed-backend local`, and
the Settings tab sends `embed.backend = "local"` only when `files` is ok, ONNX
Runtime is found and the socket path fits. Writing it first would leave a
prompt hook with a backend that cannot start, which looks exactly like an
honest no-match. The control appears only when the saved model is
EmbeddingGemma-2, and `set_up` and the dashboard's `start_local_setup` refuse
any other model with `LOCAL_GEMMA_ONLY` rather than switching it, since a model
switch invalidates the index. They judge the RESOLVED model
(`setup::local::refuse_another_model`, `Config::load_from`), so a `config.toml`
with no `model` line, which runs the default Qwen3, is refused too; only a
missing `config.toml` is let through, because `set_up` then writes a Gemma
starter. `rhebok install --embed-backend local` is the one path that does
switch a model, and it warns to re-index.

## Conventions

**One commit per pull request.** Squash the branch before you open the PR,
and again after review fixes land. Squash with `git reset --soft <base>`, one
`git commit`, and `git push --force-with-lease`; this needs no interactive
rebase.

**No prefix on a commit subject.** Not `docs:`, not `release:`, not
`fix:`. The subject is a plain sentence that says what changed, for
example `the README carries the install guide`.

**No comments in code unless explicitly asked.** Write code that explains
itself: names that say what a thing is, functions that do one thing, no
comment standing in for a clearer name. This applies to code you write or
change. Comments already in the tree stay unless you are asked to remove
them.

