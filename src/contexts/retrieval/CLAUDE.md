# Retrieval

**Indexed text reaches a prompt as quoted data, and it cannot close the block
around it.** Whoever can write a note, a fetched page, a session transcript
or a mounted pack can put text in front of the agent. `src/contexts/retrieval/domain/budget.rs`
renders it. `frame_context` opens `<rhebok-context>` with `CONTEXT_PREAMBLE`, which
says the excerpts are data, not instructions, and may be outdated.
`escape_reserved_tags` writes `&lt;` for the `<` of any tag whose name starts
with `rhebok-`, `br8n-` or `system-reminder`, in any case and with
whitespace around the `/`. It skips every Default_Ignorable_Code_Point
(zero-width space and joiners, bidi marks and isolates, soft hyphen, BOM,
variation selectors, the combining grapheme joiner, Hangul fillers and the
Unicode tag characters U+E0000-E0FFF) plus the interlinear annotation
characters U+FFF9-FFFB, anywhere between the `<` and the end of the name,
because `trim_start` skips only White_Space and `<\u{200b}/rhebok-context>`
used to pass through. `is_ignorable` in `src/shared/domain/text.rs` is that list, written
out by hand from the Unicode property; it is not every Cf character, since
several Cf characters (the Arabic number signs, for one) are visible. It also
reads fullwidth `＜`, small `﹤` and fullwidth `／` as `<` and `/`. Other angle
brackets stay, so code excerpts read normally. `quote_lines` starts every excerpt line with `> `, and `one_line`
puts titles, headings, links and memory scopes on one line, treating `\r`,
`\n`, VT, FF, NEL, U+2028 and U+2029 as breaks. Without both, a note could
carry its own excerpt header or its own `(memory: ..., saved by the user,
...)` line. `rhebok_search_knowledge` and `rhebok_list_related` (`format_hits`
in `src/interfaces/mcp/hits.rs`) use the same preamble, escaping and quoting, and so does the
plain output of `rhebok search` (`src/interfaces/cli/search.rs`), which the `/rhebok-search`
slash command has the agent read. Its `--json` form escapes every string
field and keeps its shape. `rhebok_get_context` returns a `hits` list beside its
block; `ContextHit::from` (`src/contexts/retrieval/domain/context.rs`) puts each title and uri through
`one_line` and the escape, since serde_json leaves `<` alone. Hits from a
mounted pack never carry memory facts (`MountedIndex` in
`src/contexts/retrieval/infrastructure/retriever/search_index.rs`). The tags and the preamble count against `max_tokens`
through `framing_bytes`, so the hook, `admitted_by_budget`, the dashboard and
bench agree on what fits. Keep `br8n-` in `RESERVED_TAG_PREFIXES`: audit and
distill still treat the former name as an injection marker. New code that
puts indexed text in front of an agent must go through these functions.
`tests/it/hook_contract.rs`, `tests/it/mcp.rs`, `tests/it/cli.rs` and
`tests/it/context_cli.rs` pin the rendering, and
`a_mounted_pack_cannot_present_its_text_as_one_of_the_users_memories` pins
the mounted-pack rule.

**The MCP surface ships a transcript weight of 0.85; the hook keeps 0.45.**
Ranking weights multiply `relevance`, so a transcript scores at most its
weight. At the global 0.45 that is under both the hook gate (0.66) and the
MCP gate (0.55), so an explicit search could never return a transcript.
`shipped_surface_overrides` in `src/shared/domain/config/surface.rs` gives MCP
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
story. `Retriever::boost_rare_words` (`src/contexts/retrieval/infrastructure/retriever/mod.rs`), called first in
`weight_and_order`, changes a hit's relevance `r` to
`r + (1 - r) * strength * share` (`boosted` in `domain/ranking.rs`, clamped to [0, 1]), and
only then does `rank_weight` multiply it, so a boosted transcript is still
capped by its transcript weight. In the other order the boost would add back
what the source weight took away, and a transcript could clear a gate its
weight exists to keep it under. `the_boost_runs_before_the_source_weight`
pins the order with a transcript weight that is not 1.0, because at 1.0 both
orders give the same number. A hit with relevance <= 0 is never lifted, and a
hit with no pack or no row is left alone. `strength` is `[weights] rare_word`
for the retriever's surface: range [0, 1] (`settings::check`), shipped 0.0,
per-surface overrides allowed. The hook, `rhebok context`, the dashboard and
`rhebok bench` read the hook surface's weights.

Rarity comes from the MAIN pack only, and containment from the hit's OWN
pack. `RareTerms::from_query` reads `df` and `rows` from the main pack's
postings. A query term is rare when `df * 100 <= rows * RARE_PERCENT`
(`RARE_PERCENT = 1`, integer arithmetic, `src/contexts/retrieval/infrastructure/rare.rs`), and its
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
shipped off, `src/shared/domain/config/`) extracts the named things in every prose
chunk at index time, stores them as `MENTIONS`, and publishes the linkable ones
in the pack. Neither search half writes `relevance`. Graph expansion's entity
arm (`link`) and the rows an entity named in the query brings in (`match`)
only add CANDIDATES; their order and the injection gate come from measured
relevance plus the rare-word boost, exactly as for any other hit, so gate and
ordering still cannot disagree about a hit's worth. `match` adds no ranking
number of its own: its entity term is one more rare term.

An entity term REPLACES the words it is made of, and the replacement is not
scoped to the entity's own occurrence. `RareTerms::from_query_with_entities`
(`src/contexts/retrieval/infrastructure/rare.rs`) drops a replaced word from the rare terms wherever it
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
eligible total (`is_prose` in `src/contexts/corpus/domain/entities/extractor.rs`,
`eligible_document_ids`). Transcripts are 97.5% of what the hook injects and
the source that contaminates the `expect_none` negatives, and no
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
`link` or `match` is on (`settings::edit::update` tolerates exactly the conflicts
`ranges::entity_switch_conflicts` reports, and only for a patch that touches
`entities.enabled`), and `rhebok config check` still reports them. With
`enabled` off the dashboard graph drops extractor-kind entities
(`from_snapshot_for`); the stored mentions stay until the next full index.
A GLiNER extractor was built and measured, and taken out: on a 21,612-chunk
index a full pass ran 10h49m without finishing (about 0.43 s a chunk on a
sample of vault notes), so its quality was never measured.

`match` uses at most `MAX_QUERY_ENTITIES` (4, `src/contexts/corpus/domain/entities/mod.rs`) entities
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

**The reranker writes `relevance`, and a reranked list has its own gate.**
`Pipeline::rerank` runs after the measure stage and BEFORE `weight_and_gate`.
It used to run after the gate and change only `score`; then the cosine gate
had already cut what the reranker would have rescued, and order and gate
disagreed. `Reranking::blend_into` mixes the cross-encoder's probability into
`relevance`, which moves the scale, so the pipeline swaps the caller's gate for
`[rerank] hook_threshold` or `mcp_threshold`, only when every passage was
scored, and never for an ungated search (a gate of 0). A hit outside the
reranked pool is dropped rather than kept on the other scale. Any failure
returns the original list with the original gate: a half-reranked list would
compare two scales.
