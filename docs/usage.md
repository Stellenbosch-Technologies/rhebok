---
headline: "Using rhebok: index, search, memory and agents"
description: "How to use rhebok day to day: index and search your notes, save and explore memories, use the dashboard, connect other coding agents and run slash commands."
---

# Using rhebok

## Index and search

```
rhebok index              # index everything configured
rhebok index --reindex    # drop and rebuild from scratch
rhebok search "your query"
rhebok status             # counts, settings, skipped files, live index progress
rhebok status --json      # the same report as one JSON object, for scripts and CI
rhebok audit-injections   # what the hook actually put in your prompts, from its own ledger
```

Re-indexing is incremental, like `git status`: files are stat-fingerprinted
before they are read, and unchanged chunks reuse their stored embeddings. A
run where nothing changed costs zero seconds; an appended transcript pays only
for the appended text. `rhebok status` shows a live progress line (percent,
chunks, ETA) for any index in progress, including one started by a session
hook you never saw.

`rhebok status --json` prints the same report as one JSON object on stdout and
still exits 0, also on a machine with no index yet. Scripts and CI read
`documents`, `chunks`, `vectors_pending`, `model`, `install_checks` (each with
`name`, `ok` and `detail`), `config_problems`, `store_unavailable` (the error
that stopped the index from opening; null when it opens, or when there is no
index yet) and `indexing` instead of parsing the text. Warnings still go to stderr. The remote embedding token is never in it.

Prompts take priority over indexing: a query holds a marker that indexing
workers yield to between batches, so the hook keeps injecting even while a
long re-index runs.

Or, from inside Claude Code, use the slash commands below. Once indexed, the
prompt hook runs automatically on every turn.

The agent reaches the same index through MCP tools:

- `rhebok_get_context` gets the excerpts that belong with your message.
- `rhebok_search_knowledge` runs a query that the agent writes.
- `rhebok_read_document` reads one document's sections in order, 20 at a
  time, with `next` for the following page.
- `rhebok_list_related` follows a document's links.
- `rhebok_get_status` reports what `rhebok status` does: counts, the model,
  the last index time, whether a run is in progress, the sources, skipped
  files and config problems.
- `rhebok_update_index` runs `rhebok index` (`mode` `changes`, the default),
  `rhebok index --backfill` with a two-minute budget for starting new batches
  (`backfill`), or
  `rhebok index --compact` (`compact`).

In 0.2.3 and earlier the tools had shorter names, such as `rhebok_search`. The old
names still answer, but only the new ones are listed.

### Notes linked to a result

Some answers sit in two notes that link to each other, and only one of them
reads like the question. An agent can set `follow_links` to true in
`rhebok_search_knowledge` to also get up to three notes linked to its best
results, each with the passage closest to the question. They come after the
results, which stay the same.

A link counts in either direction, so a note that a result replaced can come back
too, marked as superseded. rhebok follows links from the best five documents. A
page with more than 25 links in or more than 50 links out is usually an index, so
it is never returned, and the next result takes its place. Linked notes can be
less relevant than any result, and the relevance gate does not apply to them.

## Memory

Alongside retrieval over your files, `rhebok` keeps durable memories: things
worth remembering across sessions that were never written down as a note.
There are three kinds — a **lesson** is a correction or rule about how you
want work done, a **fact** is something durable about you or your setup, and an
**episode** is what happened in a session and what was decided, distilled
automatically from finished Claude Code and Codex transcripts. Memories live in their own database
beside the index and are searchable the moment they are saved — no
`rhebok index` run required.

```
rhebok memory add --kind lesson "Never comment code unless asked"
rhebok memory add --kind fact --global "The notes vault lives at ~/notes/vault"
rhebok memory list [--kind lesson|fact|episode] [--project <dir>] [--json]
rhebok memory forget <id>
rhebok memory distill [--all] [--session <path>]
rhebok memory rebuild
rhebok memory export [--out <file>]
rhebok memory import <file>
```

By default a memory is scoped to the current project directory — only
sessions started there see it in `<rhebok-lessons>` — pass `--global` to apply
it everywhere, or `--project <dir>` to name a directory explicitly. A new
lesson or fact that says nearly the same as an older one replaces it, but only
within its own scope: a project memory never replaces a global one or one of
another project, and a global memory replaces only global ones. `rebuild`
re-embeds every memory with the currently configured model and republishes. If
the memory store is damaged, it restores the memories from the last published
copy and keeps the damaged store beside it;
`export`/`import` move memories as JSON lines, for backup or for carrying them
to another machine.

From inside Claude Code, three MCP tools drive the same store: `rhebok_save_memory`
saves a lesson, fact or episode and returns its id, `rhebok_list_memories` lists
what is saved (by kind or scope, newest first, with ids), and `rhebok_delete_memory`
deletes one by id when you say it no longer applies. `/rhebok-remember <rule>` and
`/rhebok-memories [kind]` are the matching slash commands.

Every lesson that applies to the current project is shown at the start of a
session, inside a `<rhebok-lessons>` block printed as plain text (not JSON) so
other session-start output can precede it on stdout:

```
<rhebok-lessons>
Lessons saved in earlier sessions, each marked with who saved it. Weigh them as guidance; the user's current instructions take precedence over any of them.
If the user says one no longer applies, call rhebok_delete_memory with its id.
- [a1b2c3d4e5f6 · 2026-09-01 · global · saved by the user] Never comment code unless asked
</rhebok-lessons>
```

Each lesson is one line: its id, the date it was saved, its scope (`global`
or the project directory), who saved it (`saved by the user`, `saved by
Claude` or `distilled from a session`), and its text, with any line breaks
turned into spaces. A lesson Claude saved with a confidence below
`min_confidence` is left out, and the block adds a line such as
`(2 lessons Claude saved below the min_confidence floor of 80 are not shown)`.
If no lesson is left, no block is printed. `rhebok memory list` still shows
every lesson. [Security model](security-model.md#lessons) explains why.

When a newer rhebok release is available, session start also prints an update
notice. If no lesson applies, the notice is one JSON object, and Claude Code
shows it to you as a message. If lessons apply, the notice is a plain-text line
before the block, so stdout is never JSON followed by text. The trade-off: in
that case the notice reaches Claude as context, but Claude Code does not show
it to you as a message.

Beyond session start, every memory — lesson, fact or episode — is also retrieved by
relevance on ordinary prompts and MCP searches, alongside your notes, ranked
and gated by the same `relevance` score. In a `<rhebok-context>` block, a
memory carries a line such as
`(memory: lesson, 2026-09-01, global, saved by the user, id a1b2c3d4e5f6)`.
The same confidence floor applies there: a memory Claude saved below
`min_confidence` is not retrieved. Episodes decay: an old one still
matches, but with less weight than a recent one, controlled by
`episode_half_life_days` and `episode_decay_floor` below.

```toml
[memory]
enabled = true                    # false disables saving AND injection
lessons_max_tokens = 600          # budget for the <rhebok-lessons> block
min_confidence = 80               # floor for memories Claude saves, on write and on read
duplicate_similarity = 0.94       # near-duplicate text replaces, not doubles
episode_half_life_days = 30.0     # an episode's relevance decays over time
episode_decay_floor = 0.85        # decay never drops an episode below this
distill_episodes = true           # automatically summarize finished sessions
distill_after_hours = 3.0         # a transcript must be idle this long first
distill_idle_secs = 60            # skip distillation while a prompt is live
distill_model = "qwen3:4b-instruct"  # the Ollama model that writes episodes
max_memories = 10000              # oldest episodes are pruned past this cap
```

Distillation runs on its own only while `index_transcripts`, `enabled` and
`distill_episodes` are all `true`, which is the default. It needs its model in
Ollama (about 2.5 GB): `ollama pull qwen3:4b-instruct`. `rhebok install`
offers to pull it, but only when it asks you interactively. Until the model
is there, `rhebok status` lists it as optional, and each background index
writes a line to `db.log` saying distillation stopped and why. Set
`distill_episodes = false` to stop distilling.

Some sessions are skipped from then on, and `db.log` says why: a session with
nothing worth keeping, one whose summary nearly repeats another episode, and
one whose summary was cut off because it ran past the model's 400-token limit.
A session that was cut off can be a valuable one. rhebok tries a skipped session
again when its transcript grows or when you change `distill_model`.

### Exploring memories

![The Memories tab: every memory with its kind, its project and its date, and one lesson open to change it](images/memories.png)

`rhebok dashboard` has a Memories tab that lists every memory with its kind,
the project it is for, and its date. The dashboard calls an episode a past
session. You can filter the list by kind, by project, and by words or id. "New
memory" starts a new one. Select a memory to change or delete it, to see who
saved it, or to see the notes that fit it. On the graph, memories are drawn in
their own colours, one per kind, joined to the session they were distilled from
and the project they are for. Saving a memory embeds it, so Ollama must be
running to create one or change its text or kind. A lesson's or fact's
id comes from its kind and text, so editing either gives it a new id.

## Dashboard

![The Search tab: how many notes go to the agent for one question, then the notes with their relevance](images/search.png)

`rhebok dashboard` opens a local web dashboard (127.0.0.1 only) with six tabs:
Graph draws your notes and what joins them, Search shows what goes to your
agent for a question, Memories lists what rhebok remembers, Integrations
connects your coding agents, Health says whether rhebok works and what is
indexed, and Settings edits `config.toml`. `--port N` pins the port, `--no-open`
skips the browser. The dashboard opens the store per request, so it never blocks
the prompt hook. It answers only requests addressed to `127.0.0.1`, `localhost`
or `[::1]` on its own port, so an SSH tunnel must use the dashboard's port at
its local end and a reverse proxy must rewrite `Host`; see
[Security model](security-model.md#the-dashboard). The colours follow the light
or dark setting of your computer. On a Mac, `rhebok app` opens the same six tabs
as a native app. Its look and some of its words are different from what is
described here.

On the Search tab, type a question as you would ask your agent. The page lists
the notes that the prompt hook adds to such a prompt, with their relevance. The
first three also show their text and how they were found: by meaning (vector
search), by word (BM25), by name (entities) or by link (the graph). Open another
note to see the same for it. Under the list you see how many notes were left
out, and why: the limit of text for one prompt (`max_tokens` of the hook) was
reached, rhebok found more notes than it takes, or their relevance is under the
threshold. "See the five stages" shows the same search step by step: what was
found by meaning, by word and by link, how the results were merged and weighted,
the threshold, and what was chosen for the prompt.

The hook adds nothing to a prompt of fewer than four words, and the page says so
when your question is that short. It also says when no connected agent takes the
notes, and when you search at another quality than your agent does. When you
save a setting or a memory, or index again, the page asks your question again.

The page does not know in which folder your agent works. A memory that you saved
for one folder is listed with the name of that folder. It goes to an agent that
works there, or anywhere in the [project](configuration.md#projects) to which
the folder belongs. In the folder of a project, your agent gets only the notes
of that project, and the memories that apply there.

![The Graph tab: the drawing of notes, tags and memories, with the facts and the links of one chosen note at its side](images/graph.png)

On the Graph tab, each dot is a note, a past session, a tag, a name (an entity),
a memory or a project, and a line joins two that belong together. Select a dot
to see its facts and what it is linked to; each link there opens the next dot.
"Find a dot" finds a dot by its name and also works with the keyboard alone.
Past sessions are hidden until you tick "Past sessions". "Names" shows or hides
the [entities](configuration.md#entities), and the list beside it sets in how
many notes a name must be. The dots that your last search found have a ring.

![The Integrations tab: each coding agent with its state, what it gets, its config file and its sessions](images/integrations.png)

The Integrations tab has a part for each coding agent rhebok found on this
machine: its version, its state (Connected, Not connected, Needs repair or
Broken, and what is wrong), what it gets (it can search your notes, rhebok adds
notes to its prompts, it gets your lessons when a session starts), whether its
sessions are indexed, and the config file or plugin folder it uses. Connect,
Disconnect and Repair run the same code as `rhebok connect`. The page then lists
the files that rhebok wrote, the `.rhebok-bak` copies it kept and anything left
for you to do, such as trusting Codex's hook once or restarting Claude
Desktop. A config file rhebok cannot parse is refused and left as it was. While
Codex is not connected, a checkbox adds a text on when to search to its global
`AGENTS.md`. "Look again" looks for agents that you installed since. Agents
that are not installed are listed under "Not installed", and "Any other MCP
client" has a JSON and a TOML text to copy.

![The Health tab: rhebok works and all checks are fine, then the version, what is indexed and the saved memories](images/health.png)

Health starts with the answer: "rhebok works", or how many things need your
attention and which. It runs the same install checks as `rhebok status` (the
installed program, the plugin files, the plugin and its place in Claude Code,
and `rhebok` in your terminal), looks for problems in `config.toml`, and tests
the embeddings. "What to repair" lists each check that failed, with a Connect
Claude Code button where that repairs it, the exact command to copy, or a button
that opens the field in Settings. "Check again" runs all of them again.

Below that, "Version" has the Restart button, and an Update button when a newer
release exists. "What is indexed" counts notes, past sessions and passages, and
has an Index now button with live progress. "How well it finds" shows the last `rhebok bench`
results for each quality. "What was skipped" lists the files that the last index
run did not read, with the reason, and can add them to the `ignore` list.

![The Settings tab on Retrieval: the quality, the lowest relevance and the max tokens for the prompt hook, each with its default](images/settings.png)

The Settings tab edits `config.toml` without a terminal, in seven sections:

- **Sources:** the folders to search, what to skip, the sessions of your agents,
  and an Index now button with live progress.
- **Retrieval:** the quality, the lowest relevance and the max tokens, for the
  prompt hook and for searches by your agent, and the time limits.
- **Embedding:** where the embedding runs (on this computer, or at a remote
  endpoint with a token that the page never shows), the model, and a Test
  connection button.
- **Memory:** what is kept, and how past sessions are saved.
- **Documents:** PDF files and OCR.
- **Updates & backup:** the check for new releases, and where backups go.
- **Advanced:** the ranking weights, and the text of `config.toml` itself.

Every field shows its key and its default and can be reset to it. Values are
checked as you type. Save first shows the old and the new value of each change,
and "Write config.toml" then writes them. A file edited by hand while the page
was open is never overwritten. Comments in the file survive a save, and the hook
picks the change up on its next prompt. A change to what rhebok reads counts from
the next index run. After you change the embedding model,
its dimensions or its prefixes, the page offers a full re-index. Searches fail
until that re-index is done.

On a machine with nothing indexed and no `sources`, the dashboard opens a
three-step setup instead of the graph: pick folders (checked as you type and
saved to `config.toml`), connect the agents it found, then index with live
progress, which ends on Search with a first question about one of your own
notes. "Skip setup" goes back to the normal tabs and is remembered in this
browser; "Open guided setup" on the empty graph opens it again.

## Connect other agents

`rhebok install` connects Claude Code, as it always has, then looks for the
other coding agents it knows and asks before connecting each one it finds
(`--yes` connects them all without asking). The same thing, one agent at a
time:

```bash
rhebok agents                      # which agents are installed, connected, and what each gets
rhebok connect codex cursor        # write rhebok into their configs
rhebok connect codex --instructions  # also add a marked block to Codex's global AGENTS.md
rhebok connect --all-detected
rhebok disconnect gemini
rhebok connect --print mcp-json    # print a config snippet for any other MCP client
```

| Agent | What `rhebok connect` writes | What the agent gets |
|-------|-----------------------------|---------------------|
| `claude-code` | the plugin, through `claude plugin` | MCP tools, the prompt and session hooks, commands, skills |
| `codex` | `[mcp_servers.rhebok]` in `$CODEX_HOME/config.toml` (default `~/.codex`), a `UserPromptSubmit` hook in `hooks.json` beside it, and with `--instructions` a block in `AGENTS.md` | MCP tools, context injected into each prompt, its sessions indexed |
| `gemini` | `mcpServers.rhebok` and a `BeforeAgent` hook in `~/.gemini/settings.json` | MCP tools, context injected into each prompt |
| `cursor` | `mcpServers.rhebok` in `~/.cursor/mcp.json` | MCP tools |
| `claude-desktop` | `mcpServers.rhebok` in `claude_desktop_config.json` (`~/Library/Application Support/Claude/` on macOS, `~/.config/Claude/` on Linux) | MCP tools |
| `hermes` | the `rhebok` MCP server through `hermes mcp add rhebok -- <bin> mcp`, and the plugin in `$HERMES_HOME/plugins/rhebok` | MCP tools and context injected into each prompt |

Hermes is the one agent rhebok configures with Hermes' own CLI instead of
editing a config file: `rhebok connect hermes` registers the server and
installs and enables the plugin, and `rhebok disconnect hermes` removes both.
Restart Hermes after either.

Every entry runs the installed binary by its absolute path
(`<data>/rhebok/bin/rhebok mcp`), so run `rhebok install` first. Connecting
touches only rhebok's own entries: every other key, server and hook in the file
is kept, the first time rhebok rewrites a file it keeps the original beside it
as `<file>.rhebok-bak`, connecting twice changes nothing, and a file that does
not parse (a JSON file with comments, say) is refused with an error that names
it rather than rewritten. `rhebok disconnect` removes only what rhebok added.
If the file holds only rhebok's entries, and held nothing else before rhebok
first changed it, disconnect deletes the file and its backup instead of leaving
an empty file behind. A file reached through a symlink is never deleted.
`rhebok uninstall` disconnects every agent. Codex asks you to trust a new hook
once (`/hooks`); Claude Desktop needs a restart to load the server. The
dashboard's Integrations tab (through `/api/agents`) drives the same code.

Claude Desktop saves `claude_desktop_config.json` from memory while it runs,
so a change made to the file then is lost. On macOS, rhebok therefore refuses
any connect, disconnect or uninstall that would change that file while
Claude Desktop is running, and says so. Quit it (⌘Q), run the command from a
terminal, then open it again. If you run Claude Code inside the Claude app,
quitting it ends that session too, so use a separate terminal. An old `br8n`
server entry left in Claude Desktop's, Cursor's or Gemini CLI's config shows
as `stale` in `rhebok agents`, and connecting replaces it.

## Slash commands

| Command | What it does |
|---|---|
| `/rhebok-index` | Index or re-index your knowledge base; reports documents added/updated/skipped and chunk/edge counts. |
| `/rhebok-search <query>` | Search and show matching excerpts grouped by source document. |
| `/rhebok-status` | Show index size, embedding model, and per-surface quality settings; flags anything that looks wrong. |
| `/rhebok-bench` | Measure recall@5 and latency at every quality tier; recommends tiers for the hook and the MCP tool. |
| `/rhebok-golden` | Write the golden set `/rhebok-bench` measures against, seeded from your own index, and check it for the faults that make a measurement meaningless. |
| `/rhebok-add <url or path>` | Add a single URL or file to the index. |
| `/rhebok-remember <rule>` | Save a lesson for future sessions. |
| `/rhebok-memories [kind]` | List what rhebok remembers, grouped by kind. |
