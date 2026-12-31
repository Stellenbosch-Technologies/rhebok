# Changelog

## Unreleased

### Dashboard

- **Search shows what goes to your agent.** The tab used to open with five
  columns of scores. It now starts with the answer: how many notes go to your
  agent for the question, then the notes with their relevance, and then how many
  were left out and why. The first three notes also show their text and how they
  were found. A note that a newer one replaced says so and names the newer one.
  "See the five stages" opens the columns with everything that the search found.
- **Search says when your agent gets nothing, and why.** The prompt hook adds
  nothing to a prompt of fewer than four words, and nothing when no agent with a
  prompt hook is connected or when adding notes is switched off. The page now
  says so, and also when you search at another quality than your agent. The
  newest question always wins, also when the answer to an older one comes later.
  When you save a setting or a memory, or index again, the page asks your
  question again.
- **The dashboard has a new look, light and dark.** The menu stands on a cover
  with the rhebok, at the left on a wide window and at the top on a phone. The
  text is larger, 14 px at least, and set in IBM Plex Sans. The colours follow the
  light or dark setting of your computer. Each tab keeps the place to which you
  scrolled.
- **Health follows an index run to its end.** After "Index now" the page looked
  every two seconds whether the run was busy, so it missed a shorter run and kept
  the old counts. It now says when the run is finished and refreshes the counts,
  also when you have gone to another tab.
- **Memories shows each memory in one plain line.** A row has the first line of
  the memory, then its kind, its project and its date. You can filter by project,
  and an episode is now called a past session. "Show the notes that fit this
  memory" lists each note once, with its relevance. In a narrow window the editor
  takes the place of the list, and "Back to the list" returns you to the same row.
- **Graph works with the keyboard, and every link leads somewhere.** "Find a dot"
  finds a note, a tag, a name or a memory by its name. A click on a tag or a name
  did nothing; it now shows which notes have it. The links and tags beside the
  drawing are buttons that go to that dot. When the graph cannot be read again,
  the old drawing stays and the page says so. Two dots with the same name are
  told apart.
- **Integrations says what each agent gets.** Each agent has its state, and
  sentences such as "It can search your notes" in place of short labels. The page
  says when a setting keeps notes from an agent, and when an agent still needs
  repair after you connected it. "Refresh" is now "Look again".
- **The first-run setup no longer drops folders that you added by hand.** When
  `config.toml` changed on disk while the setup was open, the next save could
  remove the folders added there. They now stay in the list. A step that fails
  has a button to try again. The first question at the end is now a whole
  question, long enough for the prompt hook to answer.
- **Health starts with the answer.** The title says "rhebok works" or how many
  things need your attention, and "What to repair" lists them with the repair for
  each. "Check again" now also tests the embeddings. When the index cannot be
  read, the page still shows the checks and the version; it used to show only the
  error. "Retrieval quality" is now "How well it finds", "Skipped files" is "What
  was skipped", and "OCR queue" is "Scanned PDFs".
- **The tabs agree with each other.** An index run that you start on one tab, in
  the first-run setup or in a terminal shows its progress on Health and in
  Settings, and each tab reads its numbers again when the run ends. A memory that
  an agent saved, an agent that you connected on Health and a change to
  `config.toml` show when you open the tab. What you typed and did not save stays
  while you go to other tabs or open the guided setup.
- **Settings has a plain name for every field.** The `config.toml` key and the
  default stand beside it, and you can reset a field to its default. After you
  change the embedding model, its dimensions or its prefixes, a notice stays
  until the index is built again. It says that searches fail and that your
  prompts get no notes until then. The page used to say that search went on with
  the old index, and it did not notice a changed prefix.
- `/api/search` says for each hit whether a newer document replaced it
  (`superseded`), the title of that newer document (`superseded_by`), and the
  folder for which a memory was saved (`memory_project`). It also says when the hook would
  not search on so short a question (`words_needed`), and which note fits only in
  part (`cut`). What a word search finds in your saved memories is now listed
  under `bm25`.
- `/api/config` says whether rhebok knows any project (`has_projects`), also one
  that a trusted `.rhebok/project.toml` describes.

### Memory

- **One session no longer stops the others from being distilled.** Automatic
  distillation takes one session per index run. A session with nothing worth
  keeping, a near repeat of another episode, or a summary cut off at the
  400-token limit left no record, so every later run tried it again and never
  reached the next one. rhebok now records it and moves on. It tries the session
  again when the transcript grows or when you change `distill_model`. Two
  transcripts with the same file name in different project folders no longer
  take turns forever either.

## 0.4.0 — 2026-12-28

### First index

- **A new index works without downloading anything.** rhebok loaded
  LadybugDB's `vector` extension to open every database, and LadybugDB has
  removed the version rhebok needs from its download server. On a new machine
  the first `rhebok index` then wrote an index that `rhebok status`, the
  dashboard and other readers could not open. rhebok does not use that
  extension for search, so it no longer downloads or loads it. The one
  exception is a database from an early version that still holds a LadybugDB
  vector index: rhebok loads the extension if you have it, and otherwise asks
  you to run `rhebok index --compact` once. If `rhebok status` shows
  `store: UNAVAILABLE` today, `rhebok update` is enough; the index is fine.

### Embedding

- **rhebok can embed without Ollama.** `rhebok install --embed-backend local`
  downloads EmbeddingGemma 2 (about 1.1 GB) and runs it on your computer's CPU
  through ONNX Runtime 1.17 or newer, which you install first. One shared
  background process answers prompts, and it exits when it has been idle. The
  first prompt after it starts gets no context while the model loads. Indexing
  still uses Ollama when Ollama has the model. It works on macOS and Linux, only
  with EmbeddingGemma 2, and `backend = "ollama"` stays the default. You can also
  set it up from the dashboard's Settings tab. See
  [Configuration](docs/configuration.md).

- **rhebok starts Ollama when it is not running.** Searches and prompts used to
  fail until you started it by hand. Now they say that the embedding model is
  unavailable and start `ollama serve` in the background, so a later request
  works. rhebok does this only for Ollama's own local address, and at most three
  times in an hour. Set `start_ollama = false` under `[embed]` to turn it off.

- **Long files can carry a one-line summary into search.** With
  `summarize_long_documents = true` under `[embed]`, rhebok asks the chat model
  in `enrich_model` once per file with more than `long_document_chunks` chunks
  (20 by default) what the document is and what it covers, and puts that summary
  in front of every chunk of the file before it is embedded. Sessions and
  memories are never summarized. Summarizing every PDF on a corpus of 390 PDFs
  and a 57-note vault raised recall@5 from 0.81 to 0.86-0.88 at every tier,
  mostly because textbook pages stopped crowding notes out of the top five. It
  is off by default. The next `rhebok index` after you change either setting
  applies it to the files already indexed, with no `--reindex`. After the chat
  model fails, rhebok waits a day before it asks again. Both settings are in
  the dashboard's Settings tab, under Embedding. See
  [Summaries for long files](docs/configuration.md#summaries-for-long-files).

### Agents

- **rhebok connects Hermes Agent.** `rhebok connect hermes` and
  `rhebok disconnect hermes` register the MCP server with Hermes and install
  and enable the `rhebok` plugin, which injects the same relevant-context
  block before each model call that Claude Code gets. The plugin adds
  `/rhebok-status`, `/rhebok-search` and `/rhebok-index`, refreshes the index
  in the background at session start, and fails open when the `rhebok` binary
  is missing or slow. Install the binary separately; the plugin does not bundle
  it. See [Install](docs/install.md) and [Usage](docs/usage.md).

- **rhebok can prepend context to LM Studio prompts.** `rhebok plugin install
  lmstudio` writes the LM Studio prompt preprocessor under
  `~/.lmstudio/extensions/plugins/rhebok/rhebok`, bakes in the installed
  binary path, and ships a compiled production entry point and preprocessor
  test. `status`, `update` (with a backup for modified plugins) and
  `uninstall` (which leaves edits alone) are included. The plugin fails open
  when `rhebok context` is missing, slow, or returns no block. See
  [LM Studio](docs/lmstudio-plugin.md).

- **An agent's search can return linked notes too.** With `follow_links` set to
  true, `rhebok_search_knowledge` adds up to three notes linked to the best
  results, in a separate "Connected notes" section. The results do not change.
  See [Notes linked to a result](docs/usage.md#notes-linked-to-a-result).

### Memories

- **Memories survive a rhebok that is killed while it writes them.** Stopping
  rhebok during a memory write could damage the memory store for good, so that
  saving, forgetting and exporting all failed. A write now goes to a copy that
  replaces the store when it is complete, and a swap that was interrupted is
  finished by the next write. `rhebok memory rebuild` recovers a store that is
  already damaged from the last published copy.

- **Memories no longer lose text, scope or each other.** A long memory with
  headings is listed, edited and promoted whole. A new memory replaces a
  similar one only within the same project, or among global memories. Updating
  the oldest session summary when `max_memories` is reached no longer deletes
  it. A memory that is only a heading can be listed and forgotten.

### Search and indexing

- **A superseded note is labelled instead of pushed down.** The prompt hook,
  `rhebok search` and MCP search now write `(superseded by ...)` with a link to
  the replacement on the line after the hit. The default of
  `[weights] superseded` is now 1.0. It was 0.88, which with EmbeddingGemma 2
  hid old decisions even from questions about their history. Set it lower to
  hide superseded notes again.

- **Graph expansion keeps the strongest match's neighbours first.** At tiers 2,
  3 and 4 the few neighbour slots used to go to whichever document's id sorted
  first. Adjacent chunks and linked notes still take turns, and within each the
  strongest match's neighbours now come first.

- **A note keeps its title and tags when one field has an unexpected type.**
  `tags: rust` or `title: 2024` used to make rhebok drop the title, the tags and
  the status of that note.

- **Records of which documents were used are no longer lost during an index.**
  A prompt that wrote one while `rhebok index` collected them could lose it.

- **Two index runs that both find a dead run's lock no longer both continue.**
  Only one of them now takes the lock over.

### Measuring

- **`rhebok bench` can score questions that need several notes.** A golden case
  may name every note its question needs with `expect_all`. These cases get a
  table of their own at tiers 2, 3 and 4 and are not counted in recall@5. See
  [The golden set](docs/configuration.md#the-golden-set).

### Updates

- **A running rhebok that is older than the index says so.** After an update, an
  MCP server that was still running told you to run `rhebok index --compact`,
  which could not help. It now tells you to reconnect the server or restart the
  dashboard.

- **The dashboard reports an update that crashed**, and refuses to start a second
  update while one runs.

## 0.3.0 — 2026-12-01

### Upgrading

- **The first index after the upgrade rebuilds the pack once, by itself.**
  This version changes how keyword search splits words (see Search), so the
  pack an older version wrote is refused. `rhebok index`, which the session
  start runs, now sees that and rebuilds the pack from the rows already in
  the database, with no Ollama calls. Until that rebuild finishes, the
  prompt hook reports the refusal on stderr and injects nothing. Nobody has
  to run anything. On a large index the rebuild takes some minutes. The same
  repair covers every later pack format or analyzer change, and every index
  run also rebuilds an outdated memory pack.

### Entities

- **rhebok can find the named things in your text, link the chunks that share
  them, and recognise the ones a question names.** Three new switches under
  `[entities]` (`enabled`, `link`, `match`) ship off. `enabled`
  extracts people, organisations, places, IDs and similar at index time and
  draws them on the dashboard graph. `link` makes graph expansion follow
  shared entities, and `match` brings in the chunks that mention an entity
  named in the question, using at most the four rarest.
  An entity links chunks only when it is in at least 2 eligible documents and
  at most 5% of them, so linking needs at least 40 eligible documents.
  Transcripts and memories are left out, and so are documents with no
  chunks. `rhebok status` reports the extractor and the linkable entities,
  and says so when it cannot count the documents linking can use.
  With `rare_word = 0.0`, `match` adds candidates but cannot lift them. See
  [Entities](docs/configuration.md#entities).
- **Downgrading.** Every pack this version writes carries the new
  `pack.graph` layout (`BRNGRPH2`), whether or not `[entities]` is on, and the
  pack analyzer `porter+simple+default-stop/3`. A 0.2.x binary expects `/2`,
  so it refuses the whole pack when it opens it, before it reads
  `pack.graph`, and tells you to run `rhebok index --compact`. That
  compaction, run with the older binary, rewrites the pack with the `/2`
  analyzer and the old graph layout (`BRNGRPH1`), which this version still
  reads, with no entity arm. Only a build of main made after the analyzer
  moved to `/3` and before this version warns that `pack.graph` is not a
  pack.graph file.

### Search

- **A new setting, `rare_word`, lifts results that contain a query's rare
  words.** A word in at most 1% of your index's chunks, or in only one chunk
  however small the index, such as a person's name, is rare. A result whose chunk contains the query's rare words gets
  `r + (1 - r) × rare_word × share` as its relevance before the source
  weights apply, where `share` is how much of the rare-word weight the chunk
  contains. It is off by default (`0.0`). On one index, `rare_word = 0.05`
  raised recall@5 by 0.01-0.05 and let no more unanswerable questions
  through a 0.82 gate; higher values did. See
  [Ranking weights](docs/configuration.md#ranking-weights).
- **Keyword search splits words on every kind of whitespace.** It used to
  split on the space character only, so a tab, a no-break space, a line
  break or a Unicode line separator joined the words on each side into one
  token that nothing could match. Indexing and queries now split the same
  way. The pack analyzer is now `porter+simple+default-stop/3`, which is why
  the first index after the upgrade rebuilds the pack.

### MCP

- **The search tool says when retrieval degraded.** When the time budget ran
  out, or vectors, keyword search or the memory store were unavailable,
  `rhebok_search_knowledge` answered exactly as it does for a real no-match.
  It now adds one note per lost stage, so an agent can tell "nothing
  matched" from "retrieval was degraded". An embedding outage gets its own
  message. On an index that has no vectors yet, the note says that keyword
  matches from the main index were withheld and names
  `rhebok_update_index` with mode `"backfill"`.

### Dashboard

- **The Search tab shows which rare words lifted a result.** When
  `rare_word` is above 0, a row above the results lists the query's rare
  words and their weights, and each lifted result shows its relevance before
  and after the boost, before source weighting, and how much of the
  rare-word weight its chunk matches.
- **The Memories list lines its columns up.** The kind chip had no width of
  its own, so the date, scope and text started at a different place on
  `FACT`, `LESSON` and `EPISODE` rows.
- **The "Updated" banner goes away once the new version runs.** After an
  update and a restart, the Health tab still said "Updated to … Restart this
  app" until the next release. A process that already runs the version the
  update installed no longer shows it.
- **Rhebok.app's Retrieval settings show the time budget for each tier**, as
  the web dashboard has since 0.2.4.

### Indexing

- **A scanned PDF waiting for OCR is no longer listed as skipped.** The
  first pass of an index run publishes before the OCR pass reads scanned
  PDFs, and it listed every one of them under "Scanned PDFs" with the advice
  to turn on OCR, even when OCR was on and about to run. They now appear
  as a count of PDFs waiting for the OCR pass, in the Health tab, the app
  and `rhebok status` (`ocr queue:`). A PDF that OCR ran on without
  recovering any text, because the page is blank or faint or because the OCR
  engine failed, is listed under its own heading, "OCR found no text", so
  "Scanned PDFs" now means only PDFs that OCR never tried.
- **The OCR pass shows its progress.** It used to run with no progress at
  all, so the dashboard looked idle while it recognized scanned PDFs. The
  Index panel in the Health tab and the app now has an "OCR queue" row: a
  progress bar with how many of the queued PDFs have been recognized, then
  the indexing of their text, and, when no index is running, how many PDFs
  still wait for OCR. `rhebok status` names the OCR pass on its `indexing:`
  line, and `/api/progress` carries a `phase`.
- **`rhebok index --compact` works on an index that still has an embedding
  backlog.** After `rhebok index --no-embed` it stopped with "chunk row
  missing a required field". It now publishes a pack that answers by
  keywords, keeps every stored vector, and says on stderr how many chunks
  still have no vector and to run `rhebok index --backfill`.

## 0.2.4 — 2026-11-30

### Install

- **The installer puts `rhebok` on your PATH itself.** When the folder it
  links `rhebok` into is not on your PATH, `rhebok install` now adds one
  marked line to your shell profile (`~/.zshrc`, `~/.bashrc` and your bash
  login file, a fish `conf.d` file, or `~/.profile`) instead of asking you to
  copy an `export PATH=...` line. It never adds the line twice, leaves a
  profile that already names the folder alone, and skips it under `--quiet`,
  so `rhebok update` does not touch your profile. `rhebok uninstall` takes the
  line out again. `--no-modify-path` or `RHEBOK_NO_MODIFY_PATH=1` keeps the
  old behaviour.
- **The prompt that lets a coding agent install rhebok is one line.** The
  README's prompt held all nine steps, so a pasted copy went stale whenever
  the steps changed. It now points the agent at
  [docs/agent-install.md](docs/agent-install.md), which holds the steps, asks
  the person three questions in one message, accepts "defaults", and is also
  on the docs site.
- **The installer pulls the embedding model through Ollama's API.** It used
  to run the `ollama pull` program, so an install that reached Ollama in a
  container, on another machine, or through the macOS app without its
  command-line link said "cannot run `ollama pull`" and left the model
  missing. It now asks the Ollama server it already reached at
  `embed.ollama_url` to pull the model, prints the download's progress, and
  reports Ollama's own reason when a pull fails. The `ollama` program is no
  longer needed.

### Session start

- **Session-start output is one document.** When a newer release was available
  and a lesson applied, the hook printed the update notice as JSON and then the
  `<rhebok-lessons>` block as plain text. Claude Code read all of it as plain
  text, so the notice was never shown to you and Claude got the raw JSON as
  context. The notice is now a plain-text line before the block when lessons
  apply, and stays JSON when none do. When lessons apply, the notice reaches
  Claude as context but Claude Code does not show it to you as a message.

### CLI

- **`rhebok status --json` prints the status report as one JSON object.**
  Scripts, CI health checks and bug reports no longer parse the aligned text.
  It carries the same facts: the document, section and pending-vector counts,
  the stored and configured model, every install check with its `ok` flag,
  config problems, `store_unavailable` (the error that stopped the index from
  opening, null when it opens), memory and usage counts, the embedding backend,
  the hook and MCP tiers, the Ollama and OCR lines, index progress, skipped
  files, the build hash and the hook binary's verdict. It exits 0 like the text report, also with no index, and it
  never includes the remote embedding token. The text report is unchanged,
  except that it now also says when a backfill is running between batches,
  which `indexing` in the JSON already counts.

### MCP

- **Every tool is renamed to one verb-then-noun pattern:** `rhebok_search` is
  now `rhebok_search_knowledge`, `rhebok_context` is `rhebok_get_context`,
  `rhebok_related` is `rhebok_list_related`, `rhebok_index` is
  `rhebok_update_index`, `rhebok_remember` is `rhebok_save_memory`,
  `rhebok_memories` is `rhebok_list_memories`, and `rhebok_forget` is
  `rhebok_delete_memory`. The old names still answer, so an agent, a hook or
  an `AGENTS.md` that names them keeps working, but `tools/list` shows only
  the new ones. A permission rule saved for an old name, such as
  `mcp__plugin_rhebok_rhebok__rhebok_search`, no longer matches: Claude Code
  asks once for the new name.
- **New `rhebok_read_document` tool.** It reads one indexed document by the
  uri a hit carries, section by section in document order, 20 sections a page
  (at most 100), with `next` for the following page. It reads PDFs, past
  sessions and memories as well as notes. It answers from the retrieval pack,
  so it opens no database and calls no embedding server.
- **New `rhebok_get_status` tool.** It reports what `rhebok status` does: the
  documents and sections indexed, sections still waiting for an embedding, the
  model, when the index was last published, whether an index run is in
  progress, the sources, skipped files with their reasons, saved memories by
  kind and config problems. `skipped_limit` (default 20, at most 200) sets how
  many skipped files it lists. It makes no network call.
- **`rhebok_update_index` takes a `mode`.** `changes` (the default) is the
  incremental index it always ran. `backfill` embeds the sections that
  `vectors_pending` counts and reports how many are still waiting. It starts no
  new batch after two minutes, but the batch under way and the final rebuild of
  the index can run past that. `compact` rebuilds the index from its own rows with no
  embedding, which is the repair a search error asks for after an analyzer
  change. The result now carries `mode`, `embedded` and `vectors_pending`, and
  `chunks` is documented as what it always was: the sections of the documents
  the run read, not the size of the index.
- **Every tool description is rewritten in one layout:** what the tool does,
  when to use it and which tool to use instead, then parameters, behavior and
  what it returns. The parameter part adds what the schema does not say, such
  as uri schemes, the id format and how to choose a `quality` tier. The
  behavior part says what leaves the machine, what cannot be undone and how
  long a call can take. Glama's TDQS review scored the old descriptions 3 for
  parameters on four tools and 3 for behavior on `rhebok_remember`.

### Fixes

- **A wikilink to a note whose file name has a dot in it now links to that
  note.** `[[2026.11.18]]` links to `2026.11.18.md`, and
  `[[v1.2-release-notes]]` to `v1.2-release-notes.md`. The file name was cut
  at its first dot, so two daily notes both read as `2026` and a link to
  either linked to neither. `rhebok add` also no longer lists keys such as
  `2026` as ambiguous wikilink targets. A link that names only the part
  before the first dot, such as `[[v1]]`, no longer reaches
  `v1.2-release-notes.md`. On an index built before this fix, a missing link
  belongs to the note that writes it, and it comes back when `rhebok index`
  next reads that note, which happens when the note's size or modification
  time changes. A change to the note it points at does not bring it back,
  and neither does `rhebok index --compact`, which copies the stored links
  as they are. To restore it now, `touch` the note that holds the link and
  run `rhebok index`. The note is read again, and nothing is embedded again
  because its text has not changed. `rhebok index --reindex` restores every
  such link at once, but it embeds every note again.

### Indexing

- **A short embedding outage no longer ends an index run.** When Ollama or a
  remote endpoint refuses or drops a connection, or answers `429`, `502`,
  `503` or `504`, `rhebok index` tries that batch again, at most 3 times in
  all. It waits 0.5 to 1 second before the second try and 1 to 2 seconds
  before the third. Each retry prints one line on stderr that names the
  endpoint and the attempt. Before, one `503` while a server reloaded its
  model stopped the run, and the run's work was lost. Refusals of the token or
  model, a `500`, answers that do not decode, and the 120-second timeout still
  fail at once, and a prompt's own embed is still tried only once.

### Dashboard

- **The Search tab's column counts and "+ N more" lines are easier to read.**
  They were drawn at 70% and 80% of the muted text colour, which gave 3.2:1
  and 3.9:1 contrast on the page. They now use the full muted colour, which
  gives 6.1:1, above the 4.5:1 that WCAG AA asks for.

## 0.2.3 — 2026-11-26

### Scanned PDFs

- **OCR reads every scanned PDF.** rhebok now reads PDFs with
  [pdf_oxide](https://crates.io/crates/pdf_oxide) in place of pdf-inspector.
  pdf_oxide decides page by page whether the text layer can be trusted, and
  draws the pages that need OCR, so PDFium is no longer needed.
- **Apple Vision is the OCR engine on macOS.** It is part of macOS, so it needs
  no library and no model download. Elsewhere the engine is oar-ocr with the
  PP-OCRv6 models. These need ONNX Runtime, and are downloaded (about 31 MB,
  checked by SHA-256) the first time a scanned page is read. On 27 labelled
  scanned pages, word F1 was 0.943 with Vision and 0.903 with oar-ocr, against
  0.875 with the old engine. Vision took 0.09 s per page against 1.18 s, and
  peak memory fell from 1.8 GB to 550 MB.
- **A page with text and pictures of text keeps its text** and gains the OCR
  lines that its text does not already contain.
- **One page that fails costs only that page.** Before, it turned OCR off for
  the rest of the run.
- **Any OCR program or service can read the scanned pages.** With
  `ocr_engine = "command"`, rhebok runs `ocr_command` on a PNG of each page.
  With `ocr_engine = "http"`, it POSTs the PNG to `ocr_url`, with
  `RHEBOK_OCR_TOKEN` as a bearer token when it is set. Either one can answer in
  plain text or in JSON lines with boxes and confidences, and
  `ocr_timeout_secs` (default 120) limits each page. The dashboard cannot change
  `ocr_command`, because it runs a program. See "Your own OCR engine" in
  `docs/configuration.md`.
- **`pdfium_lib_path` is gone.** `rhebok config check` reports it as an
  unknown key; remove it from `config.toml`.
- **PDFs that are already indexed keep the text that the old reader got from
  them** until they change. Run `rhebok index --reindex` to read them again
  with the new reader and engines.

### Restart

- **`rhebok restart` restarts a running dashboard and index on the installed
  binary.** After an update, both keep running the old binary until they are
  restarted. A dashboard comes back on the same port, so an open browser tab
  keeps working. An index starts again with the same arguments; what it had not
  yet published is lost, and the live index is unchanged. Restart leaves any
  other holder of the index lock, such as a backup, running, and refuses while
  an update runs.
- **The Health tab's version card has a Restart button**, in the web dashboard
  and in Rhebok.app. When an index is running, the button first says what the
  restart costs.

### Search

- **Graph expansion reads only the chunks it returns.** The quality tiers that
  use the graph (2 to 4) used to load the text of every chunk in the index for
  each search. Peak memory for one of those searches fell from 735 MB to
  231 MB at 100,000 chunks. Results are unchanged.
- **The MCP server searches at the tier the config names now**, also after
  that config changes while the server runs. Before, moving the hook tier from
  0-1 to 2-4 made every prompt fail with `requires graph expansion, which
  needs an open store` until the server restarted.
- **An Ollama that fails to embed is no longer reported as a missing model.**
  Only a 400 or 404 says to run `ollama pull`. A 500 or 503 says that Ollama
  is up but failed, and to check its log.

### Native dashboard (macOS)

- **Rhebok.app ships with each release.** `rhebok install` and `rhebok update`
  place it in `~/Applications`, so you no longer build it from source.
  Homebrew, `install.sh` and the dashboard's Update button place it too.
  The app is signed ad hoc and not notarized.
- **`rhebok app` starts `~/Applications/Rhebok.app`.** If it is missing, the
  message names the fix: `rhebok install` in a release build, `make install`
  in a build from source. On Linux it says the app is macOS only.
- **A build from source never downloads the app.** `rhebok install` warns and
  points to `make install`. The app finds a Homebrew rhebok on its own.
- **`rhebok uninstall` removes `~/Applications/Rhebok.app`.** It removes only
  a bundle that rhebok placed.
- **The app's version message names the fix.** When the app is older than
  rhebok, it says to run `rhebok install`.

## 0.2.2 — 2026-11-25

### CLI

- **`rhebok search` prints plain text when its output is not a terminal**, and
  when `NO_COLOR` is set. Piping it into a file, a grep or the search slash
  command no longer writes escape bytes into the text; a terminal looks the
  same as before.

### MCP

- **Every tool returns structured output.** All seven tools declare an
  output schema and return their answer as `structuredContent` beside the
  text reply. An agent that reads only the text sees what it saw before.
- **New `rhebok_memories` tool.** It lists saved memories by kind and scope,
  newest first, with their ids. It reads only the memory pack, so it works
  while the embedding server is down.
- **`rhebok_search` says why it could not search.** A missing index, an empty
  index, an embedding server that is not reachable and a timeout each get
  their own reply and next step. Before, every one of them read "No matching
  notes found", which told the agent the user had no notes on the subject.
  `rhebok_related` is fixed the same way.
- **Tool descriptions say when to use each tool and when not to**, and
  `rhebok_context` no longer opens with "Call this FIRST".

### Native dashboard (macOS, build from source)

- **`rhebok-app` is a native macOS dashboard** with every tab of the web
  dashboard: Health, Search, Memories, Integrations, Settings, Graph and
  first-run setup. It looks and works like the web one, and the web
  dashboard is unchanged. Both now run on one shared core.
- **The release archives do not include it yet.** Build it from `app/` with
  `cargo build --release` (Rust 1.98 or newer) and run
  `app/target/release/rhebok-app`.
  `rhebok app` starts it only when `rhebok-app` sits beside the `rhebok`
  binary or in rhebok's `bin/` folder.

### Distribution

- **Each release ships an MCP bundle**, `rhebok-mcp.mcpb`, and publishes
  rhebok to the official MCP registry as
  `io.github.Stellenbosch-Technologies/rhebok`. The bundle runs an installed
  rhebok when there is one.
- **The plugin has an icon** (512 pixels square) and links to the docs and
  the issues.
- **`rhebok install` copies binary plugin files unchanged.** It used to read
  every plugin file as text, which corrupted the icon.

### Security

- **`url` is 2.5.9**, which fixes RUSTSEC-2026-0592, a stack overflow on
  nested `blob:` URLs.
- Dependency updates for cargo, the dashboard, the e2e suite and the
  release workflow's cosign installer.

## 0.2.1 — 2026-11-20

### Install

- **Homebrew.** `brew install stellenbosch-technologies/tap/rhebok`, then
  `rhebok install`. Under Homebrew, `rhebok update` runs `brew upgrade` and
  `rhebok uninstall` leaves the keg alone.
- **Pick the embedding model.** A first interactive install asks which model
  to use: Qwen3-Embedding 0.6B (the default) or EmbeddingGemma 2.
  `--embed-model qwen3|gemma` chooses without asking, and the dashboard's
  Settings tab has the same picker. Each model carries its own relevance
  gates. EmbeddingGemma 2 needs Ollama 0.40 or newer, and install and
  `rhebok status` say so on an older Ollama.
- **Or paste a link.** The same question, and `--embed-model`, take an Ollama
  library link (`https://ollama.com/library/nomic-embed-text`), a Hugging
  Face link (pulled as `hf.co/<org>/<repo>`, GGUF repositories only), a bare
  Ollama model name, or the URL of an OpenAI-compatible embedding server such
  as LM Studio. For a server, install lists the models it serves and asks for
  a token, which is now optional. The vector length is read from the model
  itself.
- **Gates for a model with no preset.** Install embeds 24 built-in sentence
  pairs with the chosen model and sets the hook and MCP gates from how it
  scores unrelated text. They are never set looser than Qwen3's 0.66 and
  0.55. Install says the estimate is coarse and that `rhebok bench` with a
  golden set is the real calibration. A model that barely tells related text
  from unrelated text gets a warning.
- **EmbeddingGemma 2's hook gate is 0.82**, up from 0.76, which let unrelated
  notes into the prompt.
- **The required model download defaults to yes** (`[Y/n]`). The optional
  model, connecting an agent and purging data still default to no.
- **Claude Code is found where its installer puts it**, in `~/.local/bin`,
  when that folder is not on `PATH` yet.
- **The summary points at the warnings.** An install that printed warnings
  ends with "Installed, but read the N lines marked ! above". A declined
  optional model is advice, not a warning.
- **Re-installing reports the gates `config.toml` holds**, not the preset's.
- **The install guide names `curl` and `zstd`**, which Ollama's Linux
  installer needs and a minimal Linux does not have.

### Retrieval

- **Tier 4 keeps its answers in the top five.** `exhaustive`, the tier MCP
  and `rhebok search` use, diversifies at `mmr_lambda` 0.7 instead of 0.5. At
  0.5 it pushed the right answer from the top five to positions six to nine
  in 7 of 179 measured questions.

### Dashboard

- **The Rhebok brand.** New palette, type and icon.
- **The Health tab** shows what the index holds, recall and search time per
  tier, and why each skipped file was skipped. **Index now** starts an index
  and shows its progress.
- **The status line** no longer repeats "rhebok". `[prehook] status` picks
  `counts` (the default), `glyph` or `words`.

### Fixes

- **Claude Desktop's config is left alone while Claude Desktop runs.** The
  running app saves its config back over any change, so connect, disconnect
  and uninstall now refuse and say to quit it first.
- **Two backups in the same millisecond** no longer share a name, so the
  second no longer overwrites the first.
- **`rhebok status` says Ollama is reachable** when only the optional model
  is missing.

### Known issue

- EmbeddingGemma 2 (`embeddinggemma-2:270m-bf16-text`) cannot be pulled on
  Linux, where Ollama says it needs MLX. Use Qwen3 on Linux.

### Community

- Questions and ideas go to
  [Discussions](https://github.com/Stellenbosch-Technologies/rhebok/discussions),
  bugs to issues.

## 0.2.0 — 2026-11-12

br8n is now **rhebok**, and lives at `Stellenbosch-Technologies/rhebok`. This
is the first release under the new name. It covers everything since br8n
0.1.0.

### Moving from br8n

- **One command moves an existing install.** `rhebok install` moves the br8n
  data and config directories (index, memories, config, env file) to their
  rhebok names, renames `BR8N_*` keys in the env file to `RHEBOK_*`, removes
  the `br8n@br8n` Claude Code plugin and marketplace, removes the old `br8n`
  link on PATH, moves every connected agent's `br8n` MCP server and Codex
  guidance block to `rhebok`, and rewrites a scheduled br8n backup. It refuses
  while a br8n index is running, and it never overwrites a rhebok directory
  that already exists.
- **Old files still read.** Backups written by br8n restore, a repo's
  `.br8n/project.toml` is still found and stays trusted, and `rhebok
  audit-injections` still counts `<br8n-context>` blocks.
- **Renamed for you:** the binary, the `RHEBOK_*` environment variables, the
  `rhebok_*` MCP tools, the `/rhebok-*` commands and skills, and the
  `<rhebok-context>` and `<rhebok-lessons>` tags.
- A br8n binary cannot update itself to rhebok. Install rhebok once with the
  one-line installer, then run `rhebok install`.

### Projects, the prehook mod and Claude Desktop Chat

- **Projects.** A project in `config.toml`, or a trusted
  `.rhebok/project.toml` in a repository, limits the prompts written in its
  directories to its own part of the index. Memories belong to the project
  they were saved in; `rhebok memory promote` makes one global. A project or
  slice can be exported as a read-only pack and mounted on another machine.
  `rhebok project show`, `explain`, `rescope` and `bench --project` explain
  and measure it.
- **The prehook mod.** The Claude Code plugin carries a `rhebok-prehook` mod
  that injects context through the running MCP server, so a prompt skips the
  process start the command hook pays. `[prehook] injector` (or
  `/rhebok-prehook`) picks the mod, the command hook, or neither.
- **Context in Claude Desktop Chat.** `rhebok context` and the new
  `rhebok_context` MCP tool return exactly what the prompt hook would inject.
  `rhebok project instructions <name>` prints text for a Chat Project that
  asks Claude to call it before each answer.

### Install and update

- **The plugin installs from a marketplace.**
  `/plugin marketplace add Stellenbosch-Technologies/rhebok` offers rhebok
  inside Claude Code. Until the program is installed, the plugin says so and
  does nothing else.
- **Models.** `rhebok install` asks once to pull the embedding model
  (`qwen3-embedding:0.6b`, about 640 MB). The session distillation model
  (`qwen3:4b-instruct`, about 2.5 GB) is optional and gets its own question,
  only in an interactive install. `--yes`, `--quiet` and `rhebok update` never
  pull it; they print how to pull it, or how to turn distillation off.
  `rhebok status` reports a missing distillation model as optional.
- **OCR is optional and says so.** OCR needs PDFium and ONNX Runtime, which
  rhebok does not bundle. On Linux, rhebok now looks for `.so` files in the
  usual library directories, including versioned ones. When the libraries are
  missing, `rhebok status` says text PDFs are indexed as usual and only
  scanned pages are skipped.
- **A missing vector extension is named.** If LadybugDB's `vector` extension
  was never downloaded (it needs network access on the first `rhebok index`),
  `rhebok status`, the dashboard and search say so and how to fix it, instead
  of reporting a busy index.
- **Update messages.** When no release has been published, `rhebok update`
  and `rhebok update --check` say so and exit 0. When GitHub refuses the
  request, the message names its rate limit for anonymous requests.
  `RHEBOK_GITHUB_TOKEN` is optional and only raises that limit.
- **Licence notices ship with the binary.** Every release archive holds
  `rhebok`, `LICENSE` and `THIRD-PARTY-NOTICES.md`, the licences of the Rust
  crates, LadybugDB's bundled libraries, OpenSSL, the dashboard's packages and
  its fonts. A rhebok binary built before this change cannot unpack such an
  archive, so `rhebok update` fails with "must contain exactly one file named
  rhebok". Reinstall once with the one-line installer. From 0.2.0 on, the
  updater takes the file named `rhebok` and ignores any other file at the
  archive root, so a later release can add a file without that break.
- **Homebrew-aware.** A rhebok that runs from a Homebrew keg leaves the
  program to Homebrew: `rhebok update` runs `brew upgrade`, and `rhebok
  uninstall` leaves the keg alone. No Homebrew tap is published yet.

### Security

- **The dashboard refuses a foreign `Host`.** Every request must name
  `127.0.0.1`, `localhost` or `[::1]` with the dashboard's own port, or it
  gets `421 Misdirected Request`. This blocks DNS rebinding, which could
  otherwise read the dashboard's search, memories and settings from a web
  page. A reverse proxy in front of the dashboard must keep `Host` as
  `127.0.0.1:<port>`.
- **Retrieved text stays inside its block.** The `<rhebok-context>` block,
  and `rhebok_search` and `rhebok_related` results, start with a fixed line
  saying the excerpts are data, not instructions, and may be outdated. Every
  line of excerpt text starts with `> `. A tag in retrieved text whose name
  starts with `rhebok-`, `br8n-` or `system-reminder` has its `<` escaped as
  `&lt;`, so a note cannot close the block early, even with invisible
  characters such as a zero-width space inside the tag. The same applies to
  the `hits` list of `rhebok_context` and to `rhebok search` output, which the
  `/rhebok-search` command reads.
- **Lessons no longer claim your authority.** The `<rhebok-lessons>` block
  says lessons are guidance and that your current instructions take
  precedence. Each lesson, and each memory line in the context block, says
  who saved it: you, Claude, or session distillation.
- **The confidence floor applies when memories are read.** A memory Claude
  saved below `[memory] min_confidence` is no longer shown or retrieved, even
  if it was saved before the floor was raised. `rhebok memory list` still
  shows it.
- **Mounted packs cannot pose as memories.** Hits from a mounted pack never
  carry a memory line.
- **[Security model](docs/security-model.md)** describes what can reach your
  prompts and how to limit it, and [SECURITY.md](SECURITY.md) says how to
  report a vulnerability.
- **Release builds** use a pinned LadybugDB library checked against a
  recorded checksum, and every workflow pins its actions to a commit.
  `cargo audit` and `npm audit` run on every pull request and weekly.

### Backups

- **Memories are backed up.** Every backup now includes the memory store.
  `rhebok restore` restores it when there is no local one; `--memories`
  replaces an existing one, which is kept beside it as
  `memory/db.before-restore-<time>`. `--force` still only overwrites
  `config.toml` and `golden.toml`. If the backup's embedding model or
  dimensions differ from your config, the memories are skipped with a warning
  that says how to restore them.
- **Manifests are authenticated.** With a backup key, each manifest carries
  an HMAC-SHA256 tag, and a restore refuses a manifest that was altered,
  renamed, has no tag, or claims to be unencrypted. Every restore prints the
  date and host the backup was written on. `--allow-unencrypted-manifest`
  accepts a manifest that says it is unencrypted while a backup key is set;
  use it only for a target nobody else can write to.
- **Upgrade note:** a restore of an encrypted backup made by an earlier
  version needs `--allow-unauthenticated-manifest` once, or run one new
  `rhebok backup` first. The manifest version is now 2, so an older rhebok
  refuses to restore backups this version writes.
- Restore writes only `config.toml` and `golden.toml` from a backup's config
  files, never any other file a manifest names.
- **`rhebok backup schedule` writes a quoted command** that runs the
  installed program, so a path with a space (the default on macOS) works.
  A schedule that is not five cron fields or an `@` macro is refused.
  `rhebok install`, which `rhebok update` runs, quotes a schedule an earlier
  version wrote unquoted, keeping its time, program and config. A
  commented-out line is left alone. A live line it cannot read is left alone
  with a warning to run `rhebok backup schedule` again.

### Search, indexing and memory

- **Claude's own searches can find past sessions.** `rhebok_search` now
  weighs transcripts at 0.85 by default, so a strong match from a past
  session can clear its gate. The prompt hook keeps transcripts out by
  default, because it fires without being asked.
- **An edit to a note's frontmatter alone is re-indexed.** Tags, `title` and
  `status` changes used to be skipped until a full `--reindex`.
- **Keyword-only search ranks by keyword score.** On an index built with
  `--no-embed`, results came back in chunk-id order; they now follow the
  BM25 ranking.
- **Faster, lighter indexing.** Each document is written in one transaction,
  and every write path commits in batches, so a full index and `--compact`
  spend far less time waiting on the disk. A pack build reads each document
  once, which cuts its memory peak by about 40%.
- **Readers no longer write.** Search, status and the dashboard open the
  index read-only, so a prompt hook killed mid-search can no longer leave the
  index unopenable.
- **The index summary counts removed documents.**
- **Distillation** defaults to `qwen3:4b-instruct` and refuses a summary the
  model did not finish. If the model is missing, the background run stops
  with a message that names the fix.
- **The MCP server** reports its own name and version and annotates each
  tool, so a client can tell the read-only searches from `rhebok_forget`.
- **The dashboard bundles its fonts** (contributed by PandaHUN777). It no
  longer loads them from Google Fonts, so opening it makes no request off your
  machine.

Release builds are for macOS on Apple silicon and Linux on x86_64 or arm64
(glibc 2.39 or newer). There is no Intel Mac build. On Windows, use the Linux
build inside WSL; native Windows support is planned.

## br8n 0.1.0 — 2026-09-27

The first public release of br8n: local, semantic search over your notes,
papers and past agent sessions, injected into your coding agent's prompts.

- **Search your own knowledge base.** Indexes Markdown, PDFs (with OCR for
  scanned pages), web pages and your past Claude Code and Codex sessions into
  a local vector, keyword and graph store. Re-indexing is incremental, so
  only changed files are read again.
- **Automatic context and on-demand search.** A prompt hook injects the most
  relevant passages when they clear a confidence gate, and an MCP tool lets
  the agent search whenever it decides to. Five quality tiers trade latency
  for recall.
- **Works with your agents.** `br8n connect` sets up Claude Code, Codex,
  Gemini CLI, Cursor and Claude Desktop, and `br8n disconnect` removes only
  what br8n added.
- **Memory.** Lessons and facts that carry across sessions, added by you or
  distilled from finished sessions, shown at the start of each session.
- **Dashboard.** `br8n dashboard` gives a knowledge graph, a search view that
  shows exactly what was injected and why, a health view with fixes for any
  problem, first-run setup, and settings for everything in the config file.
- **Local by default.** Embeddings run through Ollama on your machine, or
  through any OpenAI-compatible endpoint you point it at.
- **Encrypted backups** of your config and index to your own S3 bucket or
  Google Drive, on a schedule if you like.
- **Installs and updates itself.** `br8n install`, `br8n update` and
  `br8n uninstall`, plus a one-line installer.

Release builds are for macOS on Apple silicon and Linux on x86_64 (glibc 2.39
or newer). On Windows, use the Linux build inside WSL; native Windows support
is planned. Other platforms can build from source.
