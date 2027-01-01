---
headline: "Configure and tune rhebok: sources, tiers and embedding"
description: "Configure rhebok's sources, quality tiers, ranking weights and embedding, including local or remote embedding, scanned PDFs and the injection threshold."
---

# Configuration and tuning

## Configure

Run `rhebok status` once before writing a config — it prints the exact paths
this build of `rhebok` resolves for its config file and database. They come
from the `directories` crate and are platform-specific: on macOS the config
lives at `~/Library/Application Support/rhebok/config.toml`, not
`~/.config/rhebok/`. Don't guess the path; ask `rhebok status`.

The hook never fails over a bad config: a file it cannot parse means every
setting falls back to its default, silently. `rhebok config check` is the
strict reader. It reports syntax errors, unknown keys (with the key you
probably meant), values of the wrong type, values outside the range rhebok
accepts, and `sources` that do not exist, and exits 1 if it finds any.
`rhebok status` prints the same problems.

```bash
rhebok config path                      # where config.toml is
rhebok config check                     # every problem, with its line
rhebok config get hook.threshold        # the value in effect, default or not
rhebok config set hook.threshold 0.7    # value is read as TOML, else as a string
rhebok config set sources '["~/notes"]'
rhebok config unset hook.threshold      # back to the default
```

`set` and `unset` edit the file in place and keep your comments and ordering.
They refuse a change that would introduce a problem, write through a temporary
file and a rename, and leave the previous version beside it as
`config.toml.bak`. The dashboard's settings use the same code.

A minimal config:

```toml
sources = [
    "~/notes",
    "~/Documents/papers",
]
```

`sources` is the one setting with no default — without it there is nothing to
index but your Claude Code session transcripts (see below). Paths can be
files or directories; directories are walked recursively, honoring
`.gitignore`.

Session history from `~/.claude/projects` is indexed automatically —
`index_transcripts` defaults to `true` — because it's one of the four sources
this tool exists to search, and typically the largest one: hundreds of files
and tens of MB of transcripts on a machine used daily. Add this to decline it:

```toml
index_transcripts = false
```

Transcripts otherwise stay in the index until Claude Code's own 30-day sweep
deletes the file, so a long-lived history grows the index without limit. Set
`index_transcripts_max_age_days` to leave out anything older than that many
days, judged by the transcript file's own modification time; it defaults to
unset, which keeps every transcript regardless of age. Setting it to `0`
excludes every transcript, no matter how recent, since none can be zero days
old at the moment it is discovered. A transcript that crosses the limit is
left out of the next index run rather than deleted — turning the limit back
off, or raising it, brings it back.

```toml
index_transcripts_max_age_days = 60
```

Codex CLI sessions are indexed the same way, from `$CODEX_HOME/sessions`
(`~/.codex/sessions` when `CODEX_HOME` is unset). They get the same
ten-minute settle rule, the same `index_transcripts_max_age_days` limit, the
same ranking weight and decay as Claude Code transcripts, and finished ones are
distilled into episodes too. Each one keeps what was said by you and by Codex,
plus a one-line marker for each tool call and the first 600 characters of its
output; the model's reasoning, and the instructions and environment context
Codex injects into every session, are left out. The graph and the Health tab
say which agent a session came from. `index_transcripts = false` turns off
both agents' sessions; to decline only Codex's:

```toml
index_codex_sessions = false
```

Codex's session file format is internal to Codex and undocumented, so rhebok
reads it defensively: a line it does not recognise is skipped rather than
failing the file. Two Codex features take sessions out of that directory, and
rhebok then drops them from the index at the next run: archiving a session
moves it to `archived_sessions`, and the experimental
`local_thread_store_compression` feature rewrites sessions older than seven
days as `.jsonl.zst`, which rhebok does not read.

Some directories are skipped by default. `_templates` is the only one, and it
exists because an empty Obsidian template scores like a real note: a blank ADR
form measured 0.802 on one live vault, above the 0.66 hook gate, so a blank
form could be injected into a prompt as though it were a decision. The index
run prints how many files it skipped, so the exclusion is visible rather than
inferred from an absence.

```toml
ignore = ["_templates"]   # default; set to [] to index everything
```

The list applies to notes and to agent session files. An entry takes one of
three forms:

- **A name**, such as `_templates`, skips every file or folder with exactly
  that name, case-sensitively. `_templates2` is a different directory, and
  `Templates` is not excluded, since a vault may keep real notes under that
  name.
- **An absolute path**, such as `~/notes/drafts`, skips that file or folder
  and everything under it.
- **A glob**, any entry with `*`, `?`, `[` or `{`, is matched against the
  whole path. `*` stays inside one folder and `**` crosses folders. A glob
  with no `/`, such as `*.tmp`, is matched against each name in the path, and
  a relative glob with a `/`, such as `subagents/workflows/*/journal.jsonl`,
  matches at any depth.

A relative path such as `notes/drafts` is refused, because it is neither a
name nor a location. **If you keep notes you want to search inside a matching
directory, take the entry out**, and note that a previously indexed document
that an entry matches is removed from the index on the next run.

The dashboard's Health tab lists the files the last index run skipped, with
the reason and any operating-system error code, and can add an entry for a
file, a folder or a whole group. It shows how many listed files an entry
would hide before it is saved.

## Quality tiers

Retrieval runs at one of five tiers, each trading latency for accuracy. The
prompt hook defaults to `fast` (it fires on every turn and must stay quick);
the MCP tool defaults to `thorough` (Claude called it on purpose and can
afford to wait).

| Tier | Name | Candidates | BM25 | Graph expansion | Budget |
|---|---|---|---|---|---|
| 0 | instant | 5 | yes | no | 150ms |
| 1 | fast | 20 | yes | no | 220ms |
| 2 | balanced | 30 | yes | 1 hop | 320ms |
| 3 | thorough | 40 | yes | 1 hop | 700ms |
| 4 | exhaustive | 80 | yes | 2 hops | 1600ms |

Higher tiers widen the candidate pool. They do not change how candidates are
ordered: every tier ranks by the same cosine similarity.

By default there is no reranking stage. Ollama has no rerank endpoint, so it
cannot serve a true cross-encoder, and general chat models asked the same
question measured as noise. You can connect a reranker that runs in its own
server: see [Reranking](#reranking).

Budgets are ceilings, not targets — on that corpus every tier returned in
under 160ms. Each sits at least twice the measured warm floor, because a ceiling that trips on a
healthy machine degrades silently instead of catching a genuinely slow query.

Set a surface's tier explicitly in config:

```toml
[hook]
quality = 2

[mcp]
quality = 4
```

Change a tier's budget, in milliseconds, under its name:

```toml
[budget_ms]
exhaustive = 4000
```

Set a budget to `0` to give that tier no deadline: every stage the tier asks
for runs, however long it takes.

The new budget applies wherever that tier runs: the hook, the MCP tool,
`rhebok search --quality` and the dashboard's search. `rhebok bench` still
measures the shipped budgets. A budget is checked between stages, so a stage
that has already started always finishes. When the budget runs out, the
remaining stages are skipped, and `rhebok search` prints on stderr which
stages ran. Raising the hook's budget
does not move the five seconds Claude Code allows the hook, or the four
seconds the query embed is given.

### Who injects context into prompts

rhebok ships two ways to add context to a Claude Code prompt: the
`rhebok-prehook` mod inside the plugin, and the classic `UserPromptSubmit`
command hook. One setting picks which one does it:

```toml
[prehook]
injector = "mod"      # "mod" (the default), "command" or "off"
status = "counts"     # "counts" (the default), "glyph" or "words"
```

- `mod`: the mod injects. It asks the running `rhebok mcp` server, which keeps
  the index open, so a prompt skips the process start and index open the
  command hook pays every time. The status line shows what it found after
  the plugin name, for example `2 hits · 94 ms`. In any session where the
  mod is not running (an older Claude Code, or the mod failed to load), the
  command hook injects instead, so you never silently get nothing.
- `command`: the classic command hook injects, as before the mod existed.
  This is how to switch the mod off.
- `off`: nothing is injected. `rhebok search` and the MCP tools still work.

Switch it with `rhebok config set prehook.injector command`, from the
dashboard's Settings tab, or with `/rhebok-prehook command` inside Claude
Code. It applies to every open session from the next prompt; there is no
restart. `rhebok status` prints the current choice and `rhebok doctor` warns
when more than one plugin injects context, including an older plugin from
rhebok's former names (br8n, brain), which searches every prompt twice.

`status` picks how the mod's status line reads. Claude Code already shows
the plugin name in front of it, so none of the three repeat it.

| Style    | Notes added           | Nothing relevant         | rhebok cannot answer |
| -------- | --------------------- | ------------------------ | -------------------- |
| `counts` | `4 hits · 181 ms`     | `nothing above the gate` | `unavailable`        |
| `glyph`  | `● 4 · 181 ms`        | `○ no match`             | `▲ unavailable`      |
| `words`  | `added 4 notes`       | `nothing relevant`       | `not available`      |

`words` adds the time only when a prompt took a second or more, as in
`added 4 notes · slow, 1.3 s`. In a project, `counts` and `glyph` put the
project's name first (`api · 4 hits · 181 ms`) and `words` puts it last
(`added 4 notes from api`). Change it with `rhebok config set prehook.status
words` or in the dashboard under Settings, Retrieval, Claude Code. Like
`injector`, it applies from the next prompt.

`rhebok context --json` prints what would be injected for a prompt on
stdin, which is the quickest way to see why something was or was not
added.

### Projects

A project is a name for the part of your knowledge base that belongs to
one piece of work. rhebok picks the project from the directory a prompt is
written in: the project whose `roots` entry is the deepest parent of that
directory wins.

```toml
[projects.api]
roots   = ["~/code/api"]
include = ["file://~/notes/api/**", "tag:api", "agent:claude"]
exclude = ["tag:draft"]

[projects.api.slices.adr]
include = ["tag:adr"]
```

A rule is a URI glob (`file:///notes/**`, `claude-session://**`),
`tag:<tag>`, `type:<source type>` (`markdown`, `pdf`, `web`, `transcript`)
or `agent:claude|codex`. `rhebok config check` names any rule it cannot read.

A repository can describe its own project in `.rhebok/project.toml`
(`name`, `include`, `exclude`, `slices`). rhebok ignores that file until you
review it and run `rhebok project trust <repo>`, and any later edit untrusts
it again, so a cloned repository can never choose what rhebok injects. A
project in `config.toml` wins over a repository file at the same depth.

`rhebok project show` says which project the current directory belongs to
and why, `rhebok project list` lists them, and `rhebok status` prints both.

Inside a project, every prompt searches only that project's part of the
index: vector search, keyword search and graph expansion are all limited
to it, so a note outside the project can never be injected there. A slice
is the part of a project its own rules select. The index records which
chunks each project and slice holds; `rhebok index` keeps that current, and
after you edit a project's rules `rhebok project rescope` rebuilds it in
seconds without reindexing. Until then that project's prompts get no
context and say why, rather than searching everything.

Memories follow the project too. A lesson or fact saved anywhere inside a
project's roots applies across that project, and in no other. The
project's `memories` key picks what else it sees: `both` (the default)
adds global memories, `project` keeps them out, and `global` shows only
global ones. `rhebok memory promote <id>` makes a project memory global
without changing its id, and the dashboard's Memories tab shows each
memory's project by name.

`rhebok project explain <file or uri>` lists every project and slice a
document is in or out of and the rule that decided it. `rhebok bench
--project <name>` measures recall inside one project, over the golden
cases that set `project = "<name>"`; a project with no such cases is
reported as unmeasured, never as passing.

### Claude Desktop Chat

Chat has no prompt hooks, so rhebok cannot add context there by itself. What
it can do is give Claude a tool and ask Claude to use it. With rhebok
connected to Claude Desktop (`rhebok connect claude-desktop`), run

```
rhebok project instructions api
```

and paste what it prints into a Chat Project's instructions. It asks Claude
to call `rhebok_get_context` before answering each message, with the project's
root as `cwd`, which keeps the answer inside that project's scope and
memories. This is best effort: Claude decides whether to make the call,
unlike the Claude Code mod, which always runs. Plugin hooks do not help
here: a plugin uploaded to Claude Desktop installs with its hooks, but
Chat never runs them. Called as a tool, `rhebok_get_context` keeps the hook's
gate, weights and token budget but searches with the MCP surface's time
budget, since nothing kills a tool call at the hook's five seconds; the
mod, which passes `prehook`, keeps the hook's. For the phone or the web,
driving a Claude Code session through Remote Control gets the real prehook
instead.

### Sharing a slice with someone else

`rhebok project export team:adr --out ~/share/team-adr` writes that slice as
a standalone pack another rhebok can mount: no database, nothing to re-embed.
`--dry-run` lists every document that would leave first. Session
transcripts are left out unless you pass `--include-transcripts`, because
they hold whatever was said in a session.

On the other machine, `rhebok project mount ~/share/team-adr` registers it
under `[mounts]` and a project imports it by name:

```toml
[projects.api]
roots   = ["~/code/api"]
imports = ["team:adr"]
```

A mounted slice is searched read-only beside your own index, only inside
projects that import it. It must come from a rhebok with the same embedding
model, analyzer and pack format, or `mount` refuses it. Those are
compatibility checks, not trust checks: a mounted pack's text reaches your
prompts like your own notes do, so mount only packs from people you trust.
Its hits never carry a memory line, so a pack cannot pose as your memories.
See [Security model](security-model.md). Its documents
never get usage records on your machine. `imports` also takes a local
`<project>:<slice>`. `rhebok project unmount <name>` forgets a mount and
leaves its files alone.

Imports do not chain: if `api` imports `team:adr` and `team` imports
something else, `api` sees only `team:adr`. What a project can reach is
always readable from its own `imports`. `rhebok project show` lists each
import and what it resolves to, and `rhebok doctor` warns when a project
imports more than 5 local slices or more than 2 mounts, since every mount
is another pack opened on each prompt.

### Ranking weights

Not all relevance is equal authority. A session transcript that discusses a
note is genuinely similar to a query about that note — and still the wrong
answer, because the note is the source of truth. Retrieval therefore
multiplies each hit's relevance by a per-source-type weight before gating and
ordering:

```toml
[weights]
transcript = 0.45   # default for ordering and for the prompt hook
authority  = 0.0    # opt-in link authority, see below

[mcp.weights]       # per-surface override, field by field
transcript = 0.85   # default for rhebok_search_knowledge: Claude's own searches
```

Relevance is a score from 0 to 1, and the weight multiplies it before the
gate, so a transcript can score at most its weight. At 0.45, transcripts
cannot clear the hook's 0.66 gate at all — deliberate, since the hook fires
unasked. `rhebok_get_context` and the dashboard's search use the hook's weights
too. `rhebok_search_knowledge` ships with 0.85, so a transcript with an unweighted
relevance of about 0.65 or more clears its 0.55 gate. `rhebok search` is not
gated and shows transcripts either way.

How the defaults combine:

- The MCP surface's 0.85 applies while `[weights] transcript` is the
  shipped 0.45, even if you have an `[mcp]` table without weights.
- A global `[weights] transcript` set to any other value reaches both
  surfaces.
- `[hook.weights] transcript` and `[mcp.weights] transcript` always win for
  their surface. Writing `[weights] transcript = 0.45` does not opt the MCP
  surface out; set `[mcp.weights] transcript = 0.45` for that.
- To let the hook inject strong transcripts, raise `[hook.weights]
  transcript`.

The dashboard's Settings tab shows these results. An empty hook or MCP cell
shows the weight that surface uses with the saved config, and "shipped
default" marks the MCP transcript weight while it applies.

The 0.45 default was chosen on a small golden set over a corpus that was
mostly transcripts, where it ranked notes above the transcripts that discuss
them.

`authority` (default off) lifts well-linked notes by their inbound wikilink
count. It is a bounded lift, never a penalty: an unlinked note keeps exactly
1.0, the most-linked reaches `1.0 + authority`. Measured on a 100-case golden
set, `authority = 0.3` gains 0.02-0.03 recall at the middle tiers.

`rare_word` (default off, range 0 to 1) lifts a hit whose chunk contains the
query's rare words, for example a person's name that vector search ranks
below chunks that only look similar:

```toml
[hook.weights]
rare_word = 0.05
```

A query word is rare when it occurs in at most 1% of the chunks in your main
index. Each rare word has the weight `ln(rows / df)`: `rows` is the number of
chunks, and `df` is the number of chunks that contain the word. A rarer word
therefore counts for more. A hit's `share` is the fraction of that weight
that its chunk contains. The boost changes the hit's relevance `r` to

    r + (1 - r) × rare_word × share

and the source weights above multiply the result, so a boosted transcript is
still multiplied by its transcript weight. A hit that has no measured
relevance is not lifted. The hook, `rhebok_get_context`, the dashboard's
search and `rhebok bench` use the hook's weights, so set the value in
`[hook.weights]` or `[weights]`. `rhebok_search_knowledge` uses
`[mcp.weights]`. When the value is above 0, the dashboard's Search tab says
which notes the boost lifted. Its five stages list the query's rare words with
their `ln(rows / df)` weight, and show the relevance of each lifted hit before
and after the boost, before source weighting.

Measured on one index (598 documents, 21,612 chunks, a 228-case golden set),
`rare_word = 0.05` raised recall@5 by 0.01 at `instant` and by 0.04-0.05 at
the other tiers. At tier 4 with a 0.82 gate, it let no more questions
without an answer into the prompt, and it added about 4 ms to each query. At
0.1 and above, more such questions cleared the gate because they matched a
single uncommon word. The lift at 0.05 is small: a name whose chunk is far below its
look-alikes stays below them.

A word is rare when it occurs in at most 1% of the chunks, or in exactly one
chunk. The second rule matters only in an index of fewer than 100 chunks,
where 1% is less than one chunk: there, a word in one chunk is rare and a word
in two is not. From 100 chunks up, the 1% rule alone decides. Rarity is counted in
the main index only, so a word that occurs only in your memories or in a
mounted pack is never rare.

### Reranking

A reranker reads the question and a passage together and scores how well the
passage answers it. That is slower than comparing embeddings, and better at
putting the answer first. rhebok does not run the model itself. It calls a
server that answers `POST /v1/rerank`, the request that llama.cpp, vLLM,
Infinity and Jina share. Reranking is off until you set a URL:

```toml
[rerank]
url = "http://127.0.0.1:8088"
model = "bge-reranker-v2-m3"
```

For example, with llama.cpp and a GGUF file of the model:

```bash
llama-server --model bge-reranker-v2-m3.gguf --reranking --host 127.0.0.1 --port 8088 --ctx-size 8192 --ubatch-size 8192
```

**The question and the passages go to that URL.** Use a server on your own
computer unless you accept that your notes leave it.

| Key | Default | Meaning |
|---|---|---|
| `url` | empty (off) | The server, without `/v1/rerank` |
| `model` | `bge-reranker-v2-m3` | The model name sent to the server |
| `scale` | `logit` | `logit` when scores can be below 0 or above 1, as llama.cpp gives them; `probability` when the server already returns 0 to 1 |
| `weight` | `0.17` | How much of a hit's relevance comes from the reranker. The rest stays the embedding similarity |
| `timeout_ms` | `1500` | How long to wait for the server, at most 4000. This time is added to the tier's budget |
| `hook_threshold` | `0.72` | The injection gate for a reranked list, in place of `[hook] threshold` |
| `mcp_threshold` | `0.70` | The same for the MCP tool, in place of `[mcp] threshold` |

`instant` never reranks. `fast` and `balanced` rerank 20 candidates, `thorough`
and `exhaustive` 50. Up to a quarter of those places go to keyword matches that
the embedding ranked lower.

Mixing in the reranker's score changes the relevance scale, which is why a
reranked list has its own gates. If the server does not answer in time, or not
for every passage, rhebok keeps the usual order and the usual gate, and says so
on stderr. `rhebok bench` prints how many questions were not reranked.

On one index of about 3,400 documents, with EmbeddingGemma 2, `rare_word = 0.15`
and `bge-reranker-v2-m3` on an Apple M5 Max GPU, `rhebok bench` measured:

| Tier | recall@5 without | recall@5 with | p50 without | p50 with |
|---|---|---|---|---|
| fast | 0.85 | 0.89 | 44 ms | 281 ms |
| balanced | 0.86 | 0.89 | 63 ms | 274 ms |
| thorough | 0.86 | 0.92 | 66 ms | 753 ms |
| exhaustive | 0.87 | 0.93 | 139 ms | 764 ms |

At `exhaustive`, a gate of 0.72 cut 3 of 190 answers and let 8 of 26 questions
with no answer through. The two default gates come from that run. Another
embedding model has another scale, so run `rhebok bench` and set them yourself.

### Entities

Entities are the named things in your text: people, organisations, places,
IDs such as `ADR-0004`, acronyms, file paths, URL domains and `@handles`.
rhebok can find them at index time, link the chunks that share one, and
recognise the ones a question names. All three switches ship off:

```toml
[entities]
enabled = false   # extract entities at index time; the dashboard graph draws them
link    = false   # graph expansion also follows shared entities (tiers 2-4)
match   = false   # an entity named in the question brings in the chunks that mention it
```

`enabled` alone extracts entities and shows them on the dashboard graph. It
does not change what search returns. The first `rhebok index` after you turn
it on has no extraction stamp, so it clears and re-extracts every prose chunk;
it does not embed anything again. `link` and `match` do nothing without
`enabled`, and `rhebok config check` says so. Turning `enabled` off stops
search from using entities and the dashboard from drawing them at once; the
stored mentions stay until the next full index.

Session transcripts and memories are left out: they are not extracted, not
linked, and not counted in the totals below. Transcripts are most of what the
hook injects, and including them is not measured yet.

An entity can link chunks only when it is in at least 2 eligible documents
and in at most 5% of them. An entity in every document connects everything
to everything, and an entity in one document connects nothing. Because of the
5% limit, linking needs at least 40 eligible documents. An index with fewer
cannot link anything, and `rhebok status` says so. The `link` switch makes
graph expansion follow these entities from each seed result, rarest entity
first, inside the same cap on neighbours that adjacent chunks and wikilinks
share. Expanded chunks are candidates only: their order and the injection
gate still come from relevance and the `rare_word` boost. On the author's
index, `link` changed the candidate pools but did not change recall@5.

`match` finds the linkable entities whose name occurs in the question as a
whole phrase, longest first, and uses at most the four rarest of them (the
fewest chunks each); the words of any other entity count as ordinary words.
The chunks that mention them become candidates at
every tier, tier 1 included. For the `rare_word` boost, an entity's term
replaces the words it is made of. A replaced word is dropped from the rare
terms wherever it occurs in the question, not only inside the entity's name.
The entity's weight is `ln(rows / entity_rows)`. A chunk contains the entity
term when it mentions the entity or contains every one of its words, and its
share is never lower than the share its words alone would have given it (the
`max` in `RareTerms::share_with`), so a chunk the extractor missed, or a word
the entity replaced, still counts on its words. With
`[weights] rare_word = 0.0`, `match` adds candidates but gives them no lift,
because the lift is the rare-word boost. On the author's index, `match` raised
recall@5 by about +0.005 to +0.010 at tiers 1-4 and cost +1 to +3 ms.

`rhebok status` shows the extractor, how many entities are linkable and how
many chunks have one. A pack written before entity links, or by an older
binary, has no entity arm in its graph. `link` then changes nothing until
`rhebok index --compact` rebuilds the graph from the database, with no
embedding.

### Superseded decision records are labelled, not hidden

If a note's frontmatter says `status: superseded`, every hit from it says so,
and names the note that replaced it when its `superseded-by:` (or the other
note's `supersedes:`) resolves:

```text
[Ant for the build](file:///notes/0004-ant.md)
(superseded by [Gradle for the build](file:///notes/0005-gradle.md))
> Ant builds our code and defines the machines.
```

The prompt hook, `rhebok search` and the MCP tools all carry the label; in
JSON it is `superseded` and `superseded_by`. Claude reads the old record as
history and can open the replacement.

The `superseded` weight still exists and ships at 1.0:

```toml
[weights]
superseded    = 1.0    # lower it to hide superseded records from prompts
current       = 1.0
proposed      = 1.0    # keep at 1.0 — see below
investigating = 1.0
```

It used to ship at 0.88, to keep a replaced record out of the hook for
present-tense questions. That only worked inside a narrow window measured on
qwen3 (0.880 to 0.889). On embeddinggemma-2 the window does not exist: any value
low enough to drop the old record under the gate also drops it out of the top
five for a question that is really about its history. Lowering it is still
supported, if you would rather lose those history questions than see the old
record at all; measure your own vault with `rhebok bench` before you do.

**Leave `proposed` at 1.0.** Most notes carry no `status:` key at all and land
there — 99.9% of chunks on the vault this was measured against. Anything below
1.0 demotes your whole corpus to adjust a handful of decision records.

Only `status: superseded` demotes. Every other value, and no value at all, is
treated as current.

### Embedding options

```toml
[embed]
model         = "qwen3-embedding:0.6b"
dimensions    = 512      # truncated from the model's native width, renormalized
concurrency   = 2        # parallel chunk/embed workers during indexing; default half the cores, 1 to 4
batch         = 32       # chunks per embedding request
chunk_tokens  = 512      # target chunk size (approximate: 4 chars/token)
prefix_scheme = "qwen3"  # qwen3 | nomic | e5 | gemma | plain; usually auto-detected
keep_alive    = "30m"    # how long Ollama keeps the model resident after a request
start_ollama  = true     # start `ollama serve` when Ollama is not running at its default address
```

When the embedding model is unavailable because nothing answers at
`http://localhost:11434`, the prompt hook, SessionStart and MCP search start
`ollama serve` in the background and say so, and the next request uses it.
Its output goes to `db.ollama.log` beside the index. rhebok starts Ollama at
most 3 times in an hour: if it still does not answer after the third start,
rhebok stops trying until an hour after that start and tells you to read the
log. It never starts Ollama for any other `ollama_url`, for a remote endpoint
or for the local backend. Set `start_ollama = false` to turn this off.

rhebok has presets for two models, `qwen3-embedding:0.6b` (the default) and
`embeddinggemma-2:270m-bf16-text` (Ollama 0.40 or newer). `rhebok install
--embed-model qwen3|gemma` and the Model picker in the dashboard's Settings
set `model`, `dimensions`, both `threshold`s and clear `prefix_scheme` in one
write. The gates move with the model because each scores on its own scale:
EmbeddingGemma 2 rates unrelated text around 0.80, so qwen3's 0.66 hook gate
would let every hit through. Its presets are 0.82 for the hook and 0.68 for
MCP. For any other model, `rhebok install --embed-model` estimates both
gates from 24 built-in sentence pairs (see
[Using another embedding model](install.md#using-another-embedding-model)).
Set these fields by hand to use your own gates.

Changing `model`, `dimensions`, `chunk_tokens`, or the prefix scheme
invalidates the index; `rhebok` detects the mismatch and refuses to mix
embedding spaces — rebuild with `rhebok index --reindex`.

### Summaries for long files

```toml
[embed]
summarize_long_documents = true        # off by default
long_document_chunks     = 20          # summarize files with more chunks than this
enrich_model             = "qwen3:4b-instruct"   # the chat model that writes them
```

With `summarize_long_documents` on, rhebok asks the chat model once per long
file what the document is, what it is about and what it covers, from its title
and first 6,000 characters. A file is long when it splits into more than
`long_document_chunks` chunks. rhebok puts the two-sentence answer in front of
every chunk of that file before the chunk is embedded. A page from the middle of
a textbook then carries "this is an operating-systems textbook" with it. Short
files are not changed, sessions and memories never are, and neither is the text
that search results show.

The measurement behind this summarized every PDF, whatever its length. On a
corpus of about 21,000 chunks (a 57-note vault and 390 PDFs, mostly textbooks
and course material), it raised recall@5 from 0.81 to between 0.86 and 0.88 at
every tier. At the hook's tier, 11 golden questions were answered that were
missed before, and none was lost. Most of the 11 were questions about the vault
that textbook pages had pushed out of the top five: once the textbook pages say
what they are, they stop matching short questions about your own work. The
gate's separation did not change. On that corpus, the 54 PDFs and 5 notes with
more than 20 chunks hold about 98% of the PDF chunks; the 20-chunk default has
not been benched on its own.

It costs one chat-model call per long file, about 3 seconds each. After that,
only a new or changed long file costs a call. Calls run in parallel, up to
`concurrency`. The chat model also takes memory while it indexes:
`qwen3:4b-instruct` is about 2.5 GB to download and uses more while loaded.

The index records which files carry a summary. Changing either setting needs no
`--reindex`: the next `rhebok index` reads again only the files that do not
match, and embeds them with or without a summary. A restored backup keeps that
record, so nothing is summarized again.

If the chat model fails, rhebok stops asking it for the rest of that run, says
on stderr how many files were indexed without a summary, and waits a day before
it asks again. Until then, `rhebok index` says how long the wait has left and
indexes new or changed files without a summary. After the day, one short call
checks that the model answers before rhebok reads those files again; if it does
not, a new day's wait starts. A summary the model cut off at its length limit
keeps only its whole sentences. `rhebok index --no-embed` and `--backfill` embed
files without a summary, and the next `rhebok index` adds it.

`rhebok doctor` checks embedding agreement only on rows without a summary,
because the pack does not keep the summary a row was embedded with.

### Low-memory machines

The embedding model is the biggest resident cost in the whole pipeline —
bigger than `rhebok` itself, which peaks around 69 MB. Ollama keeps it loaded
for `keep_alive` after every request (default `30m`; ~2.4 GB for the default
model), whether or not another prompt arrives. `rhebok doctor` warns when the
machine has under 8 GiB of total memory.

Two settings bring the footprint down:

```toml
[embed]
keep_alive = "5m"    # the model unloads sooner; a cold reload back in costs
                      # about 2s on the first prompt after it expires
contextual = false    # default — leave off, since `true` loads a second
                       # model (`[embed] enrich_model`) during indexing
```

Do not lower `[hook] quality` to save memory. It saves none that has been
measured, and the `instant` tier costs recall: 0.70 against 0.90 for the
default tier on the project's own benchmark.

`rhebok doctor` reports total memory and the configured `keep_alive` on every
run, so it is the way to check the setting took effect.

### Local embedding (no Ollama)

rhebok can embed on your own computer with no Ollama. It runs EmbeddingGemma-2
on the CPU through ONNX Runtime. This is opt-in. The default stays Ollama, and
with `backend = "ollama"` nothing changes.

```toml
[embed]
backend       = "local"   # "ollama" (default) | "local": prompts and single memory saves
index_backend = "auto"    # "auto" (default) | "ollama" | "local": bulk embedding; used only when backend = "local"
model         = "embeddinggemma-2:270m-bf16-text"
keep_alive    = "30m"     # how long the embed process stays after its last request
```

**Limits.** It works on macOS and Linux. Only
`embeddinggemma-2:270m-bf16-text` can use it. Any other model is refused, and
so is `backend = "local"` beside `RHEBOK_EMBED_URL`. `prefix_scheme`, if set,
must be `gemma`. `dimensions` may not be more than 768, and `keep_alive` must
be a duration of at least 60 s, such as `"30m"`: `rhebok config check` refuses
`0`, forever, and anything under a minute.

**Install.** First install ONNX Runtime 1.17 or newer. On macOS:

```bash
brew install onnxruntime
```

On Linux, download `onnxruntime-linux-x64-<version>.tgz` (or `-aarch64-`) from
[microsoft/onnxruntime](https://github.com/microsoft/onnxruntime/releases),
and copy `libonnxruntime.so*` from its `lib` folder into `/usr/local/lib`
(see [OCR libraries](#ocr-libraries) for every folder rhebok searches). Then
run:

```bash
rhebok install --embed-backend local
```

rhebok does not bundle or download ONNX Runtime. The install checks that it is
there and that it loads. If not, it stops before it downloads anything. Then it
downloads the model files from `onnx-community/embeddinggemma-2-ONNX` on Hugging
Face (about 1.1 GB, pinned to one revision), checks each file against a pinned
sha256, and sets `backend = "local"`. A file that does not match is refused.
The files go in `models/embeddinggemma-2/` beside the index. To point rhebok at
an ONNX Runtime in another place, set `ort_dylib_path` under `[pdf]`. If
`backend = "local"` cannot be written, the install stops with a non-zero exit
and says why.

On an install whose model is not EmbeddingGemma-2, such as the default Qwen3,
`rhebok install --embed-backend local` switches the model to EmbeddingGemma-2
and tells you to run `rhebok index --reindex`. With `index_backend = "auto"`
that re-index embeds with Ollama when Ollama has EmbeddingGemma-2, and
otherwise on this computer's CPU, about 14 times slower. The dashboard's Set up
never switches the model (see Dashboard below).

**What runs.** The first prompt, or a new session, starts one background
process, `rhebok embed-serve`, for the whole machine. It holds the model,
answers every prompt and every memory save over a Unix socket (`db.embed.sock`,
mode 0600, beside the index), and exits after `keep_alive` with no embedding
request. A `rhebok status` or a dashboard check does not keep it running.
There is no launchd or systemd service. While it runs it uses about 950 MB of
memory (the design's spike measured this). A warm prompt embeds in about 18 ms
(also measured by the spike). If the data folder path is too
long for a socket (103 bytes), point `RHEBOK_DB` at a shorter path.

**The first prompt after a cold start injects nothing.** If no embed process is
running, the prompt starts one and gets no context. Its stderr says `rhebok:
local embedding model is loading — this prompt got no context`. Loading takes
a few seconds, so a prompt a little later is answered. This is by design:
loading the model inside every prompt would cost that time and about 950 MB
each time. Only the prompt hook skips the wait. Everything else that embeds
(`rhebok search`, a memory save from the CLI, MCP or the dashboard, the MCP
tools, dashboard search and its embedding test) starts the process if it is
not running and waits up to 10 s for it to load.

**Indexing.** `index_backend` is used only when `backend = "local"`; with the
default `backend = "ollama"` it is ignored. `index_backend = "auto"` decides once at the start of each bulk
run (`rhebok index`, `--backfill`, `rhebok memory rebuild`, `rhebok memory
import`). It uses Ollama if Ollama answers and has the model. Otherwise it
embeds on this computer, in the same process, on half your cores, one chunk at a
time. The run does not switch half way. It writes its choice to `db.log` and
`rhebok status` shows it. `"ollama"` and `"local"` force one.

Embedding on the CPU is slow: the design's spike measured about 3 chunks a second
against about 47 for Ollama, roughly 14 times slower. So a first index with no
Ollama runs in two steps. First it builds the index without vectors, and
keyword search works within minutes. Then it embeds the backlog, as `rhebok
index --backfill` does. An interrupted backfill resumes where it stopped.

**Dashboard.** When the saved model is EmbeddingGemma-2, Settings has an
"Embedding runs in" choice: Ollama or "This computer (no Ollama)". Choosing this
computer when it is not ready shows a Set up button. Set up checks ONNX Runtime,
downloads and verifies the model, and only then writes `backend = "local"`. It
never switches a model that is not EmbeddingGemma-2: it refuses and says so.
That includes a `config.toml` with no `model` line, which runs the default
Qwen3.
To use another model, choose EmbeddingGemma-2 first and re-index. The Health
card shows the embed process, the model files and ONNX Runtime.

**Switch back to Ollama.** Run `rhebok install --embed-backend ollama`, or set
`backend` to "Ollama" in the dashboard, or delete `backend` from `config.toml`.
You do not need to re-index. The index stamp stays the Ollama model name, and
the two backends give vectors that agree to a cosine of about 0.9999.

**When it does not work.** Run `rhebok status`. Its `embed:` line says whether
the process is running, why a load failed, whether the model files are whole,
and where ONNX Runtime is. A load failure is kept in `db.efail` beside the
index until a later load succeeds, and `db.eload` marks a start in progress. If
the failure is older than the last start, status ignores it. `rhebok doctor`
loads the model, checks the file hashes, and compares the local vectors with
Ollama's when both are there. Common causes:

| Message | Fix |
|---|---|
| ONNX Runtime could not be loaded | macOS: `brew install onnxruntime`; Linux: copy `libonnxruntime.so*` into `/usr/local/lib`. Or set `ort_dylib_path` under `[pdf]` |
| local embedding model files are missing | `rhebok install --embed-backend local` |
| the data folder's path is too long for the embed process's socket | point `RHEBOK_DB` at a shorter path |

ONNX Runtime is loaded once for each process. If the first try fails, nothing
in that process tries again, OCR included.

### Embedding somewhere other than local Ollama

rhebok embeds against local Ollama by default. To use an OpenAI-compatible
endpoint instead — LM Studio, vLLM, anything serving `/v1/embeddings` — create
a file named `env` beside your `config.toml` (`rhebok status` prints where that
is), readable only by you:

```bash
install -m 600 /dev/null "<the directory rhebok status shows>/env"
```

```
RHEBOK_EMBED_URL=http://gpu-box:1234
RHEBOK_EMBED_MODEL=text-embedding-qwen3-embedding-0.6b
RHEBOK_EMBED_TOKEN=your-token
```

`RHEBOK_EMBED_TOKEN` is optional: without it, rhebok sends no `Authorization`
header, which is what LM Studio and Ollama's own OpenAI-compatible API expect
by default. `rhebok install` can write this file for you; see
[Using another embedding model](install.md#using-another-embedding-model).

The file can hold a token, so rhebok refuses to read it unless it is mode `0600` or
tighter. rhebok reads the file itself rather than relying on your shell, because
the hook runs in a process that never sees your shell profile. A variable set
in the process environment overrides the same key in the file.

Setting `RHEBOK_EMBED_URL` switches embedding **entirely** to that endpoint:
`ollama_url` is ignored for embedding and nothing falls back to localhost, so a
failure is reported rather than silently served by a different model. Features
that run an Ollama *chat* model — episode distillation for memory, contextual
enrichment — still use `ollama_url`, so leave Ollama running if
you use them. With a remote endpoint set and `contextual` off, `rhebok
install` and `rhebok status` say that an unreachable Ollama affects only the
optional session distillation.

A remote server may unload an idle model and take longer to reload it than a
prompt can wait. rhebok loads it in the background at session start, and again
when a prompt times out; that prompt reports `loading it in the background` on
stderr and injects nothing, and the next one finds the model ready.

Indexing tries a failed batch again when the failure is likely to pass: a
refused or dropped connection, or an answer of `429`, `502`, `503` or `504`.
This applies to Ollama and to a remote endpoint. rhebok tries each batch at
most 3 times. It waits 0.5 to 1 second before the second try and 1 to 2
seconds before the third. Each retry prints one line on stderr that names the
endpoint and the attempt. If the last try fails, the run stops with the same
error as before. A token or model that the server refuses (`400`, `401`,
`403`, `404`), a `500`, an answer that does not decode, and a batch that is
still unanswered after 120 seconds are not tried again. A prompt's own embed is
never tried again, because the hook must answer within 5 seconds.

Run `rhebok doctor` after any change. It checks the file, the endpoint, the
token, the model, the dimensions, and whether the endpoint still agrees with
the vectors already in your index, and exits non-zero if anything fails.

`RHEBOK_EMBED_MODEL` is the name the server uses. The identity stamped into the
index stays `[embed] model` from `config.toml`, so pointing rhebok at another
server running the same model does not force a re-index. `rhebok doctor`'s
agreement check is what tells you whether it really is the same model.

### Scanned PDFs

rhebok reads PDFs with [pdf_oxide](https://crates.io/crates/pdf_oxide), which
turns each page's text layer into Markdown and decides, page by page, whether
that text layer can be trusted. Pages that have none, or whose text layer is
garbled, are recognized with OCR, which is optional. A page that has real text
and also images with text in them keeps its text, and gains the OCR lines that
its text does not already contain.

rhebok has two OCR engines of its own, and can use yours instead (see
[Your own OCR engine](#your-own-ocr-engine)):

- **Apple Vision**, the default on macOS. It is part of macOS, so it needs no
  library, no model download and no setup.
- **oar-ocr**, the default everywhere else. It runs the PP-OCRv6 models on
  ONNX Runtime, which rhebok does not bundle; see
  [OCR libraries](#ocr-libraries) below. It downloads the models the first time
  it reads a scanned page.

pdf_oxide also draws the page for the OCR engine, so no other library is
needed. With `ocr = "auto"` (the default), rhebok uses OCR only on pages that
need it — a text PDF costs nothing and never starts an engine. Without the
engine, text PDFs are indexed as usual and scanned pages are skipped.

Recognition does not hold up your index. `rhebok index` runs two passes: the
first reads every PDF from its text layer alone and publishes, so search works
immediately; the second runs afterwards, recognizes the pages the first pass
could not read, and republishes. A PDF that owes pages deliberately keeps its
previous fingerprint until it has been recognized, which is how the second
pass knows what to re-read. A corpus with no scanned pages never starts the
second pass at all.

```toml
[pdf]
ocr                = "auto"      # auto | off | force
ocr_engine         = "auto"      # auto | vision | oar | command | http; auto is vision on macOS, oar elsewhere
ocr_min_confidence = 0.5         # drop weaker recognition rather than index noise
dpi                = 150         # resolution at which pages are drawn for OCR
model_downloads    = "if-missing"  # if-missing | offline
```

Apple Vision was the more accurate engine on the scans it was measured on, and
it is several times faster. It has one known weakness: when lines are set with
no space between them, so that one line's descenders touch the next line's
capitals, it can read the two lines as one and return nonsense. If a scan like
that matters to you, set `ocr_engine = "oar"`.

`ocr_engine = "vision"` on Linux is an error: rhebok says so once and skips
scanned pages for the rest of the run.

A scan that already carries an OCR text layer from the scanner is read from
that layer when pdf_oxide judges it usable. `ocr = "force"` recognizes every
page again instead, which helps when that layer is poor.

oar-ocr downloads its models (about 31 MB) from oar-ocr's repository on
ModelScope (`greatv/oar-ocr`) and checks each file's SHA-256 before using it.
It keeps them in `ocr-models` beside the index, or in `$OAR_HOME` when that is
set. `model_downloads = "offline"` refuses to fetch a missing
model rather than reaching for the network. Apple Vision downloads nothing.
Use it with `model_dir` pointing at a folder that holds
`pp-ocrv6_small_det.onnx`, `pp-ocrv6_small_rec.onnx` and `ppocrv6_dict.txt`:

```toml
[pdf]
model_dir       = "/path/to/ocr-models"
model_downloads = "offline"
```

`ocr = "off"` restores the pre-OCR behaviour exactly: scanned pages are
reported and skipped, nothing is queued, and there is no second pass.

**Migrating a corpus indexed before two-pass ingestion:** run
`rhebok index --reindex` once. An ordinary run stats the corpus against the
previous run's fingerprints, and a PDF indexed by an older binary already has
a current one — so it takes the unchanged fast path, is never re-read, and the
second pass never learns it owes recognition. `--reindex` discards those
fingerprints and reads everything again.

#### OCR libraries

Apple Vision, the macOS default, needs nothing. oar-ocr needs ONNX Runtime
(1.17 or newer), which `rhebok` does not bundle. On macOS,
`brew install onnxruntime`. On Linux, download a release archive from
[microsoft/onnxruntime](https://github.com/microsoft/onnxruntime/releases)
and copy `libonnxruntime.so*` from its `lib` folder into `/usr/local/lib`.

rhebok looks for it itself, because the system loader does not search these
folders by default:

- macOS: `libonnxruntime.dylib` in `/opt/homebrew/lib`, `/usr/local/lib` and
  `/usr/lib`.
- Linux: `libonnxruntime.so` in `/usr/local/lib`, `/usr/lib`,
  `/usr/lib/x86_64-linux-gnu`, `/usr/lib/aarch64-linux-gnu` and `/usr/lib64`.
  If only a versioned file such as `libonnxruntime.so.1.20.1` is there, rhebok
  uses the highest version it finds.

If yours lives elsewhere, set `ORT_DYLIB_PATH` (it wins), or:

```toml
[pdf]
ort_dylib_path = "/path/to/libonnxruntime.so"     # .dylib on macOS
```

`rhebok status` has an `ocr:` line that names the engine. With oar-ocr and no
ONNX Runtime, it says OCR is optional and not installed, and that text PDFs
are still indexed. It is information, not a failed check; set `ocr = "off"`
to hide it.

Without the engine, `rhebok` says so once and falls back to text-layer
extraction for the rest of the run — scanned pages are skipped and reported,
exactly as they were before OCR existed. With oar-ocr, the first recognized
document also downloads the models, which takes around twenty seconds.

#### Your own OCR engine

Any OCR program or service can read rhebok's scanned pages. rhebok still finds
the scanned pages, draws each one at `dpi`, and puts the text it gets back in
reading order; your engine only reads one page image at a time.

**A command.** rhebok saves the page as a PNG in a temporary file, runs the
command with `{image}` replaced by that file's path, and deletes the file
afterwards. Without `{image}` in the command, the PNG goes to its standard
input instead.

```toml
[pdf]
ocr_engine  = "command"
ocr_command = ["tesseract", "{image}", "-", "-l", "eng+afr"]
```

The command is a list, not a shell line: each word is one argument, and nothing
is expanded. `ocr_command` can be set only in `config.toml` or with
`rhebok config set`. The dashboard refuses to change it, because it runs a
program.

**An HTTP endpoint.** rhebok POSTs the PNG (`Content-Type: image/png`) to
`ocr_url`. If `RHEBOK_OCR_TOKEN` is set, in your environment or in the `env`
file beside `config.toml` (mode 0600 or tighter), it is sent as
`Authorization: Bearer <token>`.

```toml
[pdf]
ocr_engine = "http"
ocr_url    = "http://ocr-box.local:8080/read"
```

This sends images of your scanned pages to that address. `rhebok status` names
the endpoint's host on its `ocr:` line.

**What to answer.** Either engine answers in one of three shapes:

- Plain text, one line of the page per line. rhebok keeps the order you give.
- One JSON object per line, or a JSON array of them:
  `{"text": "…", "confidence": 0.93, "box": [left, top, right, bottom]}`.
  `confidence` (0 to 1) and `box` (pixels in the image you were sent) are
  optional. When every line has a box, rhebok joins pieces of one row and reads
  a two-column page column by column. `ocr_min_confidence` drops lines below
  it; a line without a confidence is always kept.

**When it fails.** A command that exits with an error or runs longer than
`ocr_timeout_secs` (120 by default), or an endpoint that answers with an error
or too slowly, costs only that page: rhebok says so on stderr and goes on. A
command that cannot be started, an endpoint that cannot be reached or refuses
the token, or a missing `ocr_command` or `ocr_url` turns OCR off for the rest
of the run, once, with the reason.

### Calibrating the injection threshold

The prompt hook only injects a match when its relevance clears a
threshold — 0.66 by default, calibrated against a golden set of a few
hundred cases. The right number depends on your embedding
model and your own documents, not on this README. Run:

```
rhebok bench
```

against your actual corpus (or `/rhebok-bench` from Claude Code) and set
`threshold` from what it reports. When relevant and irrelevant results overlap
it says so and keeps the default rather than inventing a number:

```toml
[hook]
threshold = 0.80
```

### The golden set

`rhebok bench` measures against a golden set — queries, and the document each one
should find — at `golden.toml` beside your config, or wherever `RHEBOK_GOLDEN`
points. You do not have to write it by hand:

```
rhebok golden init     # a starter set, seeded with real documents from YOUR index
rhebok golden check    # every problem in it, reported at once
```

`init` is worth using even if you would rather write the file yourself, because
the expensive part is not the schema: every case must name a uri that resolves
in your own index, and one that does not scores 0 forever while looking exactly
like a retrieval miss. `init` takes up to 25 real uris and titles from the
index, spread across it, and writes them as commented-out stubs. The file
therefore parses to zero cases and `rhebok bench` refuses it until you fill some
in — deliberately, because a case with an empty query is a valid case that gets
scored, and on a small corpus an empty query scores as a HIT.

`check` reports the faults that make a measurement mean nothing rather than mean
less: a uri that is no longer in the index, two cases asking the same question,
a case that names no document, a query that repeats its own target's title (the
title was indexed, so such a query is scored on string matching and keeps
passing after a change that broke everything else), and too few `expect_none`
cases to calibrate the threshold above. Read its last line: when a check did not
run — an index it could not open, or a file holding no cases — it says the
result is NOT a clean bill of health.

A question that only makes sense with several notes in front of you takes
`expect_all`, and every note in the list has to be returned:

```toml
[[case]]
query = "what did we choose for deploys, and what did it replace"
expect_all = ["file:///notes/deploy.md", "file:///notes/old-deploy.md"]
```

`rhebok bench` counts these in a table of their own and leaves them out of
recall@5. It searches as `rhebok_search_knowledge` does, and prints how many of
the questions got every note today, and how many would if the search returned
the next three documents as well, below the relevance gate or not. A warning
under the table says when searches ran out of time or there were fewer than
three more documents to add.

### Why a question missed

Under the recall table, `rhebok bench` prints two sections for the prompt
hook's tier. They only measure; neither changes how rhebok ranks.

**What comes first.** For every question whose first result was not the
answer, the table says where that result sits relative to the answer: in the
same folder, in an overview note or a folder up to two levels above, in a
folder up to two levels below, or elsewhere, by document type. An overview note
is a `README`, `index`, `_index` or `overview` file, or a note named after its
folder. Session transcripts and saved memories have rows of their own. `and
lost` counts the questions whose answer was not in the top five documents
either. `by chance` is how many first places each kind would take if a wrong
chunk were drawn from your index at random. A kind far above its chance count is
one that rhebok confuses with the answer; a large count near it may only mean
that you have many such documents.

**Hubs.** A hub is a chunk that is near everything, so it comes back whatever
the question is. The bench takes up to 5,000 chunks, spread evenly over the
index, and finds the 10 nearest neighbours of each. Skewness says how unevenly
chunks come back, and `never returned` is the share that no chunk asked for. A
sample leaves some chunks out by luck alone, so both have a `by chance` column
to read them against. A chunk is a hub when it comes back more than two standard
deviations above the average. `first results that are hubs` then compares
questions that got a wrong first result with questions that got the right one:
hubs cost you answers only if the first share is clearly larger.

The last list names up to five documents that reach the top five for three or
more questions they do not answer, with the share of all chunks each one holds.
A document can be a right answer that your golden set does not name, so look at
it before you leave it out of the index.

Every question's first result, its kind and the rank of its answer are in
`bench-latest.json` beside your config. An index of 11 chunks or fewer, or one
without vectors, has no hubs section.

### When to add cases

Keep adding cases as retrieval misses things. One caution: a recall figure
belongs to the golden set AND the corpus it was measured against, so editing
either makes the previous number incomparable. `rhebok bench` records a hash of
the file with every run and tells you when it moved.
