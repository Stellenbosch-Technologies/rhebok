# Embedding

**A model with no preset gets gates estimated from its own scores.**
`embedding::calibrate::measure` embeds the 24 built-in `PAIRS` with the real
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
ignored, needs Ollama with qwen3). `installation::model::apply_custom` estimates on a
model change, and on a re-install only while the gates are still Qwen3's.
`tests/it/setup_model.rs` pins it through a bag-of-words stub Ollama.

**ONNX Runtime loads once per process, through `onnx::ensure_loaded`, and a failure is final.**
OCR (`loaders::pdf`) and local embedding (`local_model::model::OrtGemma`, `rhebok
doctor`, `installation::local::runtime_ready`) all reach it through `onnx::environment`
or `onnx::ensure_loaded`, and nothing else in `src/` calls `ort::init_from`. The
reason is `ort`: it returns a recoverable error the first time it cannot load
the library and PANICS on the next attempt, so `onnx::Latch` keeps the first
outcome, error or panic caught by `catch_unwind`, and every later caller reads
it back. `rhebok index` runs OCR and the in-process local embedder in one
process, so two loaders with two latches would each be allowed one attempt and
the second would abort the run. A new caller goes through the latch; a second
`init_from` anywhere reopens that crash.

**One embed server per machine, and the lock is `flock`, not fcntl and not a
connect.** `local_model::socket::bind_single` takes a short-lived `db.embed.sock.lock`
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
`embedding::timed_out` says false for it, and `find_context.rs` matches it on its own arm
through `embedding::local::starting`; stderr says `local embedding model is
loading`. The alternative, an in-process load, costs about 726 ms and 951 MB
on every prompt that finds the server gone. The cost is one empty prompt after `keep_alive` idle. SessionStart
starts the server too, so the usual first prompt is warm. Do not "fix" the
empty prompt by waiting for the load. Only the prompt hook fails fast
(`embedding::for_prompt_hook`, `LocalEmbedder::failing_fast`, reached through
`configured_for_prompt_hook` from `find_context` and `rhebok context --prehook`);
every embedder `for_config` returns starts the server on `NoServer`, waits up to
`CLI_READY_LIMIT` (10 s) for it, and retries once, so a memory save, an MCP
search, a dashboard search or an automatic distillation after `keep_alive`
waits for the load instead of failing. `settings::check` refuses a `keep_alive`
under 60 s with `backend = "local"` (`LOCAL_KEEP_ALIVE_SHORT`), because
`embed-serve` would ignore it and stay up 30 minutes. Only an embedding request
resets the server's idle clock; a `Stats` probe or an empty connection
(`rhebok status`, the dashboard, SessionStart's connect) does not.

**`index_backend = "auto"` decides once per bulk run, at the start.**
`embedding::bulk::for_bulk` probes Ollama once (reachable and has the model), picks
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
`embeddinggemma-2:270m-bf16-text` (`settings::check`, `installation::local::check`,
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

**The reranker's server lives here because three contexts need it, and it is
found by its command line.** `reranker_server` starts `llama-server` for
retrieval and SessionStart, `installation::reranker` sets it up and stops it,
and `diagnostics` reports it; `embedding` is the only context all three may
use. rhebok starts it only with `[rerank] start_server`, and only when a
connection is refused: a timeout or a 503 means a server is there, and a second
one could not bind the port. It shares Ollama's start limits (`autostart::decide`:
one start per 30 s, three per hour) but counts them in `db.rstart`.
`stop_servers` matches a `llama-server` whose arguments name rhebok's own model
file, never a recorded pid and never the port, so a server the user runs is
never stopped. `start` checks only the model's size, because hashing 636 MB
does not fit in a prompt; `rhebok reranker setup` checks the checksum.
`--log-verbosity 2` is there because llama.cpp otherwise logs several lines for
every passage of every search.
`--no-slots` and `--cors-origins localhost` keep a web page in the user's browser
from reading what the server was sent: llama.cpp allows every origin by default.
