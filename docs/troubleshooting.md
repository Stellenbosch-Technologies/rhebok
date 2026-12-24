---
headline: "Troubleshoot rhebok: no results, stale index, install errors"
description: "Fixes for common rhebok problems: no results, files missing from search, a model mismatch, an index from an older version, local embedding and update messages."
---

# Troubleshooting


Start with `rhebok status`; it names most problems and their fixes.
`rhebok doctor` goes deeper: it checks the embedding endpoint, the machine's
memory, and which plugins inject context. The background indexer and the daily update check
write their output to `db.log`, beside the index
(`~/Library/Application Support/rhebok/db.log` on macOS,
`~/.local/share/rhebok/db.log` on Linux).

**No results.** The index may not exist yet, or may be empty. Run
`/rhebok-index` (or `rhebok index`) and check the reported document count.
`rhebok status` also shows document and chunk counts directly.

**A file never turns up in search.** `rhebok status` lists what the last index
skipped and why. A scanned PDF is skipped when OCR could not run; the
message names the missing library. OCR is optional and its libraries are not
bundled; see [Scanned PDFs](configuration.md#scanned-pdfs).

**Results look stale, or `rhebok status` reports a model mismatch.** The index
was built with a different embedding model than the one currently configured.
Embeddings from different models are not comparable, so `rhebok` refuses to
mix them. Rebuild with `rhebok index --reindex`.

**`rhebok index` says an older version built the database with a vector
index.** Early versions stored a vector index that only LadybugDB's `vector`
extension can remove, and LadybugDB no longer offers that extension for the
version rhebok uses. Your index still answers. Run `rhebok index --compact`
once: it rebuilds the database from the stored rows, without the extension and
without embedding anything again. If the message is about the memory store,
run `rhebok memory rebuild`.

**Saving a memory fails with `Corrupted wal file` or "the memory store could
not be opened".** In 0.3.0 and older, stopping rhebok in the middle of a
memory write could damage the memory store. Run `rhebok memory rebuild`: it
restores your memories from the last published copy and prints where it keeps
the damaged store. Newer versions write to a copy, so this no longer happens.

**`store: UNAVAILABLE`, and the vector extension "is not installed".** rhebok
0.3.0 and older downloaded that extension the first time they built an index,
and the download no longer exists. Run `rhebok update`. The index you have
works as it is.

**Past sessions never appear in your prompts.** That is the default. The
prompt hook weighs transcripts at 0.45, below its gate, so it injects your
notes and memories instead. `rhebok_search_knowledge` and `rhebok search` do find
sessions. See [Ranking weights](configuration.md#ranking-weights) to change
it.

**`db.log` says "distillation stopped for this run".** The session
distillation model is not in Ollama. Run `ollama pull qwen3:4b-instruct`, or
set `distill_episodes = false` under `[memory]`.

**Claude Code says rhebok is not installed.** The plugin is installed but the
`rhebok` program is not, or the plugin can't find it. Install rhebok with the
[install guide](install.md). The plugin looks for `rhebok` on the PATH Claude
Code started with, then in rhebok's own folder.

**rhebok's context arrives twice, or `rhebok status` says a second rhebok plugin is
installed.** Claude Code has rhebok's plugin from two places, for example from a
plugin directory and from `rhebok install`, and both copies run the hooks. Run
`rhebok install`: it keeps its own copy and removes the other.

**The dashboard answers `421 Misdirected Request`.** It serves only requests
addressed to `127.0.0.1`, `localhost` or `[::1]` with its own port. Open the
address `rhebok dashboard` prints. Through an SSH tunnel, the tunnel's local
port must be the dashboard's port: start it with `rhebok dashboard --port 7331`
and forward with `ssh -L 7331:127.0.0.1:7331 <host>`. Behind a reverse proxy,
make the proxy rewrite `Host` to `127.0.0.1:<dashboard port>`; see
[Security model](security-model.md#the-dashboard), which also covers `Origin`.

**`rhebok index` prints "retrying in 0.8s, attempt 2 of 3".** The embedding
server refused or dropped a connection, or answered `429`, `502`, `503` or
`504`, and rhebok is trying that batch again. One such line is normal while
Ollama restarts or a remote server reloads its model. If all 3 tries fail, the
run stops with the server's error; see
[Embedding somewhere other than local Ollama](configuration.md#embedding-somewhere-other-than-local-ollama).

**Update messages.** "No rhebok release has been published yet" means there is
nothing to update to. "GitHub refused the request" usually means GitHub's
limit of 60 anonymous requests an hour; see
[Update](install.md#update).

**With local embedding, the first prompt gets no context.** The embed process
was not running, so the prompt started it. Stderr says `local embedding model
is loading`. The model takes a few seconds to load, so a prompt a little later
is answered. See
[Local embedding (no Ollama)](configuration.md#local-embedding-no-ollama).

**With local embedding, no prompt gets context.** Run `rhebok status` and read
the `embed:` line. It says if the model failed to load and why. The usual
causes are ONNX Runtime missing (`brew install onnxruntime` on macOS, the
release archive's `libonnxruntime.so*` in `/usr/local/lib` on Linux), model files
missing or damaged (`rhebok install --embed-backend local`), or a data folder
path too long for the embed process's socket (point `RHEBOK_DB` at a shorter
path). `rhebok doctor` checks each of them. To go back to Ollama with no
re-index, run `rhebok install --embed-backend ollama`.

**Everything returns empty and nothing seems to work.** Confirm Ollama is
running: `ollama list`. (If you embed with the local backend, see the two
entries above.) If it's not, `rhebok`'s embed calls fail
silently by design — the hook is built to degrade to no injection rather than
error out mid-prompt — so this failure mode looks identical to "nothing
matched." Start Ollama and try again.
