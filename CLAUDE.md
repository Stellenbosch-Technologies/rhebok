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

Every file belongs to one business area, called a context, and to one layer
inside it. `tests/it/architecture.rs` fails on a misplaced file, a wrong-way
dependency and a broken layer, and it allows no exceptions. Only `src/main.rs`
and `src/lib.rs`, the crate's two roots, sit outside the folders.

The test reads names, not types, so it cannot see I/O reached through a method
or a function of another module (`path.exists()`, `Config::load()`). That is
yours to keep to.

```
src/
  contexts/
    corpus/          documents, chunks, links, entities, loaders, index runs, usage
    retrieval/       search, ranking, the context block
    memory/          lessons, facts, episodes, distillation
    projects/        which project a folder is in, trust, slices, mounts
    embedding/       Ollama, OpenAI-compatible, local model, ONNX
    agents/          connecting Claude Code, Codex, Cursor and the rest
    settings/        check, edit and view the config
    backup/          snapshots, encryption, S3, Drive
    installation/    install, update, restart, migrate
    diagnostics/     status, doctor, stats, the graph view
    evaluation/      bench, golden set, injection audit
  shared/
    domain/          types that several contexts use
    infrastructure/  store, pack, index lock, project scopes, files, paths, clock, logs
  interfaces/        parse input, call a context, print output
    cli/             one file per command
    mcp/             one file per tool
    hook/            the prompt and session-start hooks
    http/            the dashboard server and its routes
```

Two questions place any piece of code. Which business area is it about? That
is the context. What kind of code is it? That is the folder inside it:

| Kind of code | Folder |
|---|---|
| A rule or type that does no I/O | `domain/` |
| Something that changes state | `application/commands/`, one file, named with a verb |
| Something that answers a question | `application/queries/`, one file, named with a verb |
| Database, network, file or process work | `infrastructure/`, called from a command or a query |
| Parsing input or printing output | `interfaces/`; only `bench`, `golden`, `doctor` and `plugin` print as they go |
| Choosing the embedding backend | `embedding/infrastructure/choose_backend.rs` for a query, `bulk.rs` beside it for an index run, nowhere else |

| To add | Start here |
|---|---|
| A config key | the field in `shared/domain/config/`, its range in `settings/infrastructure/ranges.rs`; the code that uses it in its own context |
| A ranking factor | the formula as a function on plain values: weights in `shared/domain/config/weights.rs`, lifts in `retrieval/domain/ranking.rs`; applied in `retrieval/infrastructure/retriever/` |
| A search setting | a method on `RetrieverBuilder` in `retrieval/infrastructure/retriever/builder.rs` |
| Something a search must do afterwards | a variant of `FollowUp` in `retrieval/domain/follow_up.rs`, done in `run_follow_ups.rs`. A search changes nothing itself, except that it announces its embed with `QueryPriority` so an index run yields |
| An MCP tool | the command or query in its context, one file in `interfaces/mcp/`, and in its `mod.rs` the `mod` line and `every_tool()`; the instructions text if an agent should know when to use it |
| A CLI command | the command or query in its context, one file in `interfaces/cli/`, and in its `mod.rs` the `mod` line, a `Cmd` variant and its match arm |
| An HTTP route | the command or query in its context, the route in `interfaces/http/routes.rs`, its description in `fern/openapi/dashboard.yml` |
| A file type to index | a loader in `corpus/infrastructure/loaders/` and its case in `load_target` there; a `Kind` and its extension in `corpus/infrastructure/discover.rs`, or files of that type are skipped silently |
| An agent to connect | a file in `agents/infrastructure/`, an `AgentId` in `agents/domain/agent.rs`, its arm in `connector` in `registry.rs`; `interfaces/hook/prompt_agent.rs` if it has a prompt hook |
| An embedding backend | `embedding/infrastructure/`, one arm in `choose_backend.rs` and one in `choose` in `bulk.rs` |
| A doctor check | `diagnostics/infrastructure/doctor.rs`, reading through a reader and never `IndexWriter` |
| A bench measurement | the measuring in `evaluation/infrastructure/`, the calculation in `evaluation/domain/`, the printing in `evaluation/application/commands/run_bench.rs` |
| A file beside the index | a method on `IndexPaths` in `shared/infrastructure/index_paths.rs`, which owns the `db.*` names; only a staged or set-aside copy is named beside the code that writes it |
| An install, update or setup step | `installation/infrastructure/`, called from the file in `installation/application/commands/` that names the action |
| A place to store backups | `backup/infrastructure/remote/`, both matches in `targets.rs` beside it, its settings in `shared/domain/config/` |
| The text a prompt receives | `retrieval/domain/budget.rs`; read `retrieval/CLAUDE.md` first |
| A database read | a method on `IndexReader` in `shared/infrastructure/store/query.rs` |
| A database write | a method on `IndexWriter` in `shared/infrastructure/store/index_writer.rs` |
| A file in the pack | one value per row: `PackBuilder` in `shared/infrastructure/pack/builder.rs`; a file derived from the database: written where `reindex.rs` and `compact.rs` in `corpus/infrastructure/` publish; read either in `Pack::open` |
| Something that must not run beside an index | `IndexLock` in `shared/infrastructure/index_lock.rs`, taken before the first write |
| A rule in a project file | `ProjectConfig` in `shared/domain/project_rules.rs` and `RepoProjectFile` in `repo_project.rs` beside it; checked by `validate_repo` in `projects/domain/project.rs`; applied in `resolve_project.rs` (the active project) and `shared/infrastructure/project_scopes.rs` (every project, for indexing) |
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

`src/contexts/memory/` is the example to copy. A command or a query that needs
more than its arguments is a handler with `new` and `handle`; the rest are one
function, as in `retrieval/application/queries/`. A command with four or more
optional parts gets a builder, and the builder takes as arguments what must not
be forgotten, as `SaveMemory::builder` takes the origin.

## Build and test layout

**Three cargo features, all on by default.** `local-embed` is the no-Ollama
embedding backend: it turns on `onnx` (the `ort` crate, which `ocr` turns on
too) and nothing else, and a build without it makes `settings::check` refuse
`backend = "local"` with `NO_LOCAL_EMBED_BUILD`. `backup` pulls in the S3, Google
Drive and encryption crates behind `rhebok backup`; `ocr` is
`pdf_oxide/rendering` (pure-Rust page drawing for OCR) plus the two engines in
`src/contexts/corpus/infrastructure/loaders/ocr/`: Apple Vision through
`objc2-vision` on macOS, and `oar-ocr` 0.11 on ONNX Runtime everywhere. PDF text itself comes from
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
packages and the OFL texts of its typefaces. Its LadybugDB section is an explicit map
of the libraries in lbug's `third_party` directory that `liblbug.a` links,
each to its licence source. The script fails when a mapped library is gone,
when a licence text is missing or has no licence terms, and when lbug
bundles a directory the map neither maps nor lists as unlinked. Update the
map when it fails; never bypass it, or a LadybugDB bump drops a notice
without anyone seeing. On the other side, `installation::download::extract_single`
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
request only when it changes that job's lockfile, manifest or `audit.toml` (or
`audit.yml`). `app/.cargo/audit.toml` lists the one advisory the app's audit
accepts, and why.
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

## Invariants that are not obvious from the code

They sit beside the code they are about. Read the one for the area you change
before you change it, and add a new one there:

| Area | File |
|---|---|
| Search, ranking, entities, the text a prompt receives | `src/contexts/retrieval/CLAUDE.md` |
| Memories | `src/contexts/memory/CLAUDE.md` |
| Indexing and backfill | `src/contexts/corpus/CLAUDE.md` |
| Embedding backends, the embed server, ONNX Runtime | `src/contexts/embedding/CLAUDE.md` |
| Install, update, setup | `src/contexts/installation/CLAUDE.md` |
| Backup and restore | `src/contexts/backup/CLAUDE.md` |
| The database, the pack, transactions | `src/shared/infrastructure/CLAUDE.md` |
| The dashboard server | `src/interfaces/http/CLAUDE.md` |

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

