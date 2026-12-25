use crate::contexts::evaluation::domain::golden_check::{Doc, TITLE_ECHO_THRESHOLD};
use crate::contexts::evaluation::domain::threshold::MIN_NEGATIVE_CASES;

// ---------------------------------------------------------------------------
// `rhebok golden init`
// ---------------------------------------------------------------------------

/// How many documents `init` seeds.
///
/// Not 5 and not 200. Five is `MIN_NEGATIVE_CASES`, a floor for one class, and
/// a 5-case golden set measures noise; 200 stubs is a file nobody reads to the
/// bottom, and the seeds are only useful if the user actually looks at each one
/// to write a question about it. 25 is a sitting's work, is five times the
/// floor, and the expensive part — 25 correct paths — is already done. The
/// maintainer's own set is 222 cases; the file says so, and says to keep going.
pub const SEED_CASES: usize = 25;

/// `n` documents spread across the corpus, deterministically.
///
/// Sorted by uri, then sampled at an even stride rather than taken from the
/// front. Sorting groups a corpus by directory and source, so the first `n` of
/// a sorted list are `n` documents from ONE folder — a golden set drawn from
/// one corner of the corpus measures that corner. Striding walks the whole uri
/// space, so the seeds span directories, source types and topics.
///
/// Deterministic (no sampling, no shuffle) so `init --force` twice produces the
/// same file, and so a user comparing two runs is comparing runs.
pub fn choose_seeds(docs: &[Doc], n: usize) -> Vec<Doc> {
    let mut sorted: Vec<Doc> = docs.to_vec();
    sorted.sort_by(|a, b| a.uri.cmp(&b.uri));
    if sorted.len() <= n || n == 0 {
        return sorted;
    }
    // `i * len / n` for i in 0..n. With len > n the step is strictly greater
    // than one, so the indices are strictly increasing and no document is
    // seeded twice.
    (0..n)
        .map(|i| sorted[i * sorted.len() / n].clone())
        .collect()
}

fn quote_toml(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The starter file: schema, rules, and `seeds.len()` commented cases.
///
/// The seeded cases are COMMENTED OUT, and that is the central decision here.
/// Written live, with `query = ""` for the user to fill in, the file would
/// parse as a perfectly valid golden set the instant it is written — and
/// because `golden_path()` prefers the file beside the config over the repo
/// fixture, `rhebok bench` would immediately start scoring 25 empty queries and
/// printing a recall number for them. A fabricated measurement that looks like
/// a real one is the failure mode this project is organised against.
///
/// Commented, the file parses to ZERO cases, and `bench` refuses it by name:
/// "no [[case]] entries — nothing to benchmark". Every case the user completes
/// makes the set one case bigger and still honest.
pub fn starter_toml(seeds: &[Doc]) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "\
# Your golden set: queries, and the document each one should find.
#
# `rhebok bench` scores retrieval against this file and nothing else. It is the
# only objective signal for whether a change to chunking, fusion or ranking
# helped or hurt.
#
# THIS FILE MEASURES NOTHING YET. Every case below is commented out, so it
# parses to zero cases and `rhebok bench` will refuse it. That is deliberate: a
# case with an empty query is a VALID case, and a valid case with an empty
# query gets scored — the empty string is embedded, whatever comes back is
# compared against the expected document, and the result lands in recall
# looking exactly like a real one. It does not even reliably score as a miss:
# on a small corpus an empty query scores as a HIT. Uncomment a stub, write
# the query, and the set is one honest case big.
#
#   1. Uncomment a case below and write the query.
#   2. `rhebok golden check`   — catches uris that no longer resolve, duplicate
#                               queries, and queries that echo their target's
#                               title.
#   3. `rhebok bench`          — measures.
#
# ---------------------------------------------------------------------------
# THE FOUR SHAPES OF A CASE
# ---------------------------------------------------------------------------
#
#   [[case]]
#   query  = \"why did the connection pooler drop sessions\"
#   expect = \"file:///notes/postgres.md\"          one acceptable answer
#
#   [[case]]
#   query      = \"where did I write down the deploy rollback steps\"
#   expect_any = [\"file:///runbook.md\", \"file:///deploy.md\"]
#                                                 several; ANY one is a hit
#
#   [[case]]
#   query       = \"what is our parental leave policy\"
#   expect_none = true                            nothing should answer this
#
#   [[case]]
#   query      = \"what did we choose for deploys, and what did it replace\"
#   expect_all = [\"file:///deploy.md\", \"file:///old-deploy.md\"]
#                                                 every one is needed; scored in
#                                                 its own table, not in recall
#
# A case is never both: `expect_none` alongside `expect` is refused, because
# its hits would belong to two classes at once.
#
# A FIFTH shape measures memory instead of the corpus, and it is scored in its
# own section of `rhebok bench` — never folded into the recall table above,
# because memory text runs 10-2000 plain characters against 1024-2048 possibly
# enriched chunks, and mixing the two populations is exactly the mistake this
# project has shipped phantom regressions from before:
#
#   [[memory_case]]
#   kind      = \"fact\"
#   text      = \"The notes vault lives at ~/notes/vault.\"
#   queries   = [\"where is the notes vault on disk\"]      should retrieve it
#   negatives = [\"how do I bake sourdough\"]              should not
#
# ---------------------------------------------------------------------------
# THE RULES THAT DECIDE WHETHER THIS MEASURES ANYTHING
# ---------------------------------------------------------------------------
#
# recall@5 counts distinct DOCUMENTS, not chunks. Four chunks of one note are
# one document, so a case is a hit when its document is among the first five
# DISTINCT documents returned. You do not need to name a chunk, a heading or a
# page — name the document.
#
# QUERIES MUST NOT ECHO DOCUMENT TITLES. A title is in the text that was
# indexed, so a query that repeats it is scored on string matching rather than
# on retrieval, and it will keep passing after a change that broke everything
# else. Each stub below prints its document's title for one reason: so you can
# ask the question you would have asked if you had forgotten that title.
# `rhebok golden check` warns when a query repeats {pct:.0}% or more of its own
# target's title.
#
# NEGATIVE CASES NEED GENUINELY ABSENT SUBJECTS. `expect_none` is the only
# class that can calibrate the `[hook] threshold`: it is what a query with no
# answer scores, and the gate has to sit above that. So the subject must be
# absent from the CORPUS, not merely off-topic — if any note mentions it in
# passing, the case measures that note. Check before you write one. Two traps
# that have already cost this project a calibration:
#   * A note saying \"topic X lives elsewhere\" is not an answer to a question
#     about X, so \"we don't document that here\" does not disqualify a subject.
#   * If you index your own Claude Code transcripts, the session in which you
#     WROTE these queries becomes a document containing all of them. Write
#     negatives about subjects that have never come up in a session, or
#     measure with `index_transcripts = false`.
#
# {min} negative cases is the floor below which nothing can be calibrated. It
# is a floor, not a target.
#
# ---------------------------------------------------------------------------
# HOW BIG
# ---------------------------------------------------------------------------
#
# {seeded} documents are seeded below, spread across your corpus by uri. That
# is a start, not a set — the maintainer's own is 222 cases. Keep adding cases
# as retrieval misses things; a miss you noticed and did not write down is a
# regression you will not detect.
#
# One more rule, and it is the one people break: a recall figure belongs to
# the golden set AND the corpus it was measured against. Change this file and
# the previous number is not comparable, however tempting the subtraction.
# `rhebok bench` records a hash of this file with every run and will tell you.

",
        pct = TITLE_ECHO_THRESHOLD * 100.0,
        min = MIN_NEGATIVE_CASES,
        seeded = seeds.len(),
    ));

    if seeds.is_empty() {
        s.push_str(
            "\
# ---------------------------------------------------------------------------
# NO DOCUMENTS WERE SEEDED
# ---------------------------------------------------------------------------
#
# Your index could not be read, or contains no documents, so there are no real
# uris to seed from. That matters: a case must name a uri that resolves in
# YOUR index, and a hand-typed one that does not scores 0 forever while
# looking exactly like a retrieval miss.
#
# Run `rhebok index`, then `rhebok golden init --force` to rewrite this file
# with real documents.

",
        );
    }

    for (i, d) in seeds.iter().enumerate() {
        s.push_str(&format!(
            "# --- {n} {bar}\n\
             # {title}\n\
             # [[case]]\n\
             # query = \"\"\n\
             # expect = {uri}\n\n",
            n = i + 1,
            bar = "-".repeat(66usize.saturating_sub(format!("{}", i + 1).len())),
            title = d.title,
            uri = quote_toml(&d.uri),
        ));
    }

    s.push_str(&format!(
        "\
# ---------------------------------------------------------------------------
# NEGATIVE CASES — subjects your corpus genuinely does not cover
# ---------------------------------------------------------------------------
#
# These name no document, so nothing can be seeded: only you know what is
# absent. {min} is the floor, and the floor is not the goal.

",
        min = MIN_NEGATIVE_CASES
    ));
    for i in 0..MIN_NEGATIVE_CASES {
        s.push_str(&format!(
            "# --- negative {n} {bar}\n\
             # [[case]]\n\
             # query = \"\"\n\
             # expect_none = true\n\n",
            n = i + 1,
            bar = "-".repeat(57usize.saturating_sub(format!("{}", i + 1).len())),
        ));
    }
    s
}
