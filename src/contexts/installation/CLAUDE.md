# Installation

**A fresh install pulls only what it needs, and asks separately for the
rest.** `installation::ollama::ollama_models` returns required models (the embedder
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

**A missing release is a result, not an error.** A 404 from GitHub's
`/releases/latest` makes `installation::release::fetch_latest` return `Ok(None)`.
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
replaced server refuses it (`run_index_mode_given` in `src/interfaces/mcp/update_index.rs`) instead of writing
its own format over the index, and
`Manifest::was_written_by_an_older_pack_builder` is false for a newer pack, so
an older rhebok's no-op `rhebok index` no longer "repairs" it downward. Memory
writes from a replaced server are NOT guarded: the memory lands in
`memory/db`, the memory pack is published in the old analyzer, and the next
`rhebok index` by the installed rhebok republishes it. `install` reports the
`rhebok mcp` processes started from `paths.bin` that it left running
(`installation::restart::running_mcp_servers`, a process scan matched on the exact binary
path so a test never counts a developer's live servers) as a warning, because
warnings are what `install --quiet` still prints under `rhebok update`.

**`rhebok embed-setup` exists because `rhebok install --quiet` is not a setup
command.** Install also migrates a br8n install, registers the plugin and
repairs every connected agent, none of which a dashboard click for local
embedding should do. `embed-setup` (hidden) is the install's local-backend half
and nothing more: check the model, remote conflicts and the socket path,
check that ONNX Runtime loads, download and verify the model, and only then
write `backend = "local"` (`installation::local::set_up`). The dashboard's Set up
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

**Nothing writes `backend = "local"` before the model is ready.** The config
write is the last step of `set_up` and of `install --embed-backend local`, and
the Settings tab sends `embed.backend = "local"` only when `files` is ok, ONNX
Runtime is found and the socket path fits. Writing it first would leave a
prompt hook with a backend that cannot start, which looks exactly like an
honest no-match. The control appears only when the saved model is
EmbeddingGemma-2, and `set_up` and the dashboard's `start_local_setup` refuse
any other model with `LOCAL_GEMMA_ONLY` rather than switching it, since a model
switch invalidates the index. They judge the RESOLVED model
(`installation::local::refuse_another_model`, `Config::load_from`), so a `config.toml`
with no `model` line, which runs the default Qwen3, is refused too; only a
missing `config.toml` is let through, because `set_up` then writes a Gemma
starter. `rhebok install --embed-backend local` is the one path that does
switch a model, and it warns to re-index.
