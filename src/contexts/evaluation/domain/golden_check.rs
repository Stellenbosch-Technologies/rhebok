//! `rhebok golden` — build a golden set out of your own index, and check it.
//!
//! `rhebok bench` is the only objective signal this project has for whether a
//! change to retrieval helped or hurt, and it is useless without a golden set.
//! The barrier to writing one is not the schema — it is that every case must
//! name a uri that resolves in the USER'S index, so a hundred cases means a
//! hundred hand-typed paths, each of which scores 0 forever if it is wrong and
//! looks exactly like a retrieval miss while doing it.
//!
//! `init` therefore seeds from `IndexReader::all_doc_keys`: real uris, real titles,
//! nothing to type. `check` is the other half — the rules that decide whether a
//! set measures retrieval at all live in prose in CLAUDE.md and nothing has
//! ever enforced them.
//!
//! Everything here is deliberately split into pure functions over `&[Case]`
//! plus one thin IO shell, because the interesting failures (a query that
//! echoes its own target's title, a corpus that could not be enumerated) are
//! exactly the ones that cannot be reached from a test that needs a live store.

use crate::contexts::evaluation::domain::golden_set::{missing_uris, parse_golden, Case, Golden};
use crate::contexts::evaluation::domain::threshold::MIN_NEGATIVE_CASES;
use crate::shared::domain::analyze::analyze;
use anyhow::Result;
use std::collections::{HashMap, HashSet};

// ---------------------------------------------------------------------------
// The corpus, as this module needs to see it.
// ---------------------------------------------------------------------------

/// One indexed document: what a golden case can name, and what it is called.
///
/// The title is carried because the title-echo check needs it and
/// `all_doc_uris` does not return it — that method is `(doc_id, uri)`, not
/// `(uri, title)`. `all_doc_keys` is `(doc_id, title, uri)` and is the one
/// query that answers both halves of `check` at once.
#[derive(Debug, Clone, PartialEq)]
pub struct Doc {
    pub uri: String,
    pub title: String,
}

/// Whether the corpus could be enumerated, and if not, why not.
///
/// This type exists to make the skip path unrepresentable-as-success. Folding a
/// store failure into an empty document list would make `missing_uris` report
/// EVERY case as missing — a store failure wearing the costume of a user error
/// — and folding it into "no problems" would report a check that never ran as
/// passed. That second one is the house failure mode (silent degradation) in
/// its purest form, so the absent case carries its reason and `check_cases`
/// records it as SKIPPED rather than as either verdict.
#[derive(Debug, Clone)]
pub enum CorpusView {
    Enumerated(Vec<Doc>),
    Unavailable { reason: String },
}

impl CorpusView {
    fn docs(&self) -> Option<&[Doc]> {
        match self {
            CorpusView::Enumerated(d) => Some(d),
            CorpusView::Unavailable { .. } => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Problems.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// The set is measuring something other than what it claims. Exit non-zero.
    Error,
    /// Judgement call, reported with the evidence so the user can make it.
    Warning,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub severity: Severity,
    /// First line, and any continuation lines already indented by the builder.
    pub text: String,
}

impl Problem {
    fn error(text: impl Into<String>) -> Self {
        Problem {
            severity: Severity::Error,
            text: text.into(),
        }
    }
    fn warning(text: impl Into<String>) -> Self {
        Problem {
            severity: Severity::Warning,
            text: text.into(),
        }
    }
}

/// What `check` found, and what it could not look at.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub problems: Vec<Problem>,
    /// Checks that did not run. Never empty and silent at the same time: the
    /// summary line reads differently when this is non-empty, because "no
    /// problems found" and "no problems found among the checks that ran" are
    /// different claims and only the second one was established.
    pub skipped: Vec<String>,
    pub cases: usize,
    pub negatives: usize,
    /// Documents enumerated, or `None` when the corpus could not be read.
    pub corpus_documents: Option<usize>,
}

impl Report {
    pub fn errors(&self) -> usize {
        self.problems
            .iter()
            .filter(|p| p.severity == Severity::Error)
            .count()
    }
    pub fn warnings(&self) -> usize {
        self.problems
            .iter()
            .filter(|p| p.severity == Severity::Warning)
            .count()
    }

    /// The last line, which is the only line most readers will act on.
    ///
    /// Three outcomes, not two. A run with no errors but a skipped check has
    /// NOT established that the set is clean, and saying so is the entire
    /// reason `CorpusView::Unavailable` carries a reason instead of being an
    /// empty vector.
    ///
    /// "did not run" rather than "could not run": a file with no cases skips
    /// every per-case check for a reason that is not an outage, and both
    /// reasons print through this one line.
    pub fn summary(&self) -> String {
        let (e, w) = (self.errors(), self.warnings());
        let counts = format!(
            "{e} error{}, {w} warning{}",
            if e == 1 { "" } else { "s" },
            if w == 1 { "" } else { "s" }
        );
        if !self.skipped.is_empty() {
            format!(
                "{counts} — and {n} check{} did not run, so this is NOT a clean bill of health",
                if self.skipped.len() == 1 { "" } else { "s" },
                n = self.skipped.len()
            )
        } else {
            counts
        }
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        for s in &self.skipped {
            out.push_str(&format!("SKIPPED {s}\n"));
        }
        if !self.skipped.is_empty() && !self.problems.is_empty() {
            out.push('\n');
        }
        // Blank line between problems: every message here is several lines and
        // wraps its continuations under the tag, so run together they read as
        // one paragraph and the count at the bottom is the only way to tell how
        // many there were.
        for (i, p) in self.problems.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            let tag = match p.severity {
                Severity::Error => "ERROR  ",
                Severity::Warning => "WARNING",
            };
            out.push_str(&format!("{tag} {}\n", p.text));
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&self.summary());
        out
    }
}

// ---------------------------------------------------------------------------
// The individual checks, as pure functions.
// ---------------------------------------------------------------------------

/// 1-based case numbers whose query is empty or only whitespace.
///
/// `parse_golden` accepts these: `validate` asks only whether a case names a
/// document or declares itself negative, and `query = ""` satisfies neither
/// arm's concern. `rhebok bench` then embeds the empty string and scores the
/// case against whatever comes back.
///
/// The first draft of this comment, and of the message `check_cases` prints,
/// said that folded "a guaranteed miss" into recall. MEASURED, IT DOES NOT: a
/// 4-case set with two empty queries, run against a 6-document scratch corpus,
/// read recall@5 = 1.00 at all five tiers — the empty queries scored as HITS,
/// because with six documents in the corpus almost any result contains the
/// target inside the first five DISTINCT documents. Which direction it moves
/// recall depends on the corpus, so the honest statement is the weaker and more
/// alarming one: an empty query is scored exactly like a real one, and the
/// number it contributes is not a measurement of anything.
///
/// This is why `init` writes its seeded cases COMMENTED OUT: an uncommented
/// stub with an unfilled query parses as a perfectly valid golden set.
pub fn blank_queries(cases: &[Case]) -> Vec<usize> {
    cases
        .iter()
        .enumerate()
        .filter(|(_, c)| c.query.trim().is_empty())
        .map(|(i, _)| i + 1)
        .collect()
}

/// Queries that appear more than once, with every 1-based case number.
///
/// Compared on `trim().to_lowercase()`: retrieval does not distinguish two
/// queries differing only in case or trailing space, so counting them as two
/// cases weights that one question twice in recall while looking like breadth.
///
/// Blank queries are excluded. They are all "duplicates" of each other by
/// construction, and reporting a file's five unfilled stubs twice — once as
/// blank, once as duplicates — buries the one line that says what to do.
pub fn duplicate_queries(cases: &[Case]) -> Vec<(String, Vec<usize>)> {
    let mut order: Vec<String> = Vec::new();
    let mut seen: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, c) in cases.iter().enumerate() {
        let key = c.query.trim().to_lowercase();
        if key.is_empty() {
            continue;
        }
        let entry = seen.entry(key.clone()).or_default();
        if entry.is_empty() {
            order.push(key);
        }
        entry.push(i + 1);
    }
    order
        .into_iter()
        .filter_map(|k| {
            let v = seen.remove(&k)?;
            if v.len() > 1 {
                Some((k, v))
            } else {
                None
            }
        })
        .collect()
}

/// 1-based case numbers that both declare `expect_none` and name a document.
///
/// `Case::validate` already rejects this, so on the normal path this returns
/// empty — but it BAILS on the first one, and `check`'s contract is to report
/// every problem in one pass. `check` falls back to an unvalidated parse when
/// `parse_golden` refuses (see `load_cases`) precisely so this can enumerate
/// all of them instead of the user fixing one, re-running, and finding the
/// next.
pub fn contradictory_cases(cases: &[Case]) -> Vec<usize> {
    cases
        .iter()
        .enumerate()
        .filter(|(_, c)| c.is_negative() && !c.needs_several() && !c.acceptable().is_empty())
        .map(|(i, _)| i + 1)
        .collect()
}

/// 1-based case numbers that name no document and do not declare themselves
/// negative.
///
/// `Case::validate`'s OTHER arm, and the one `check` used to have no check for
/// at all. The consequence was not a missing warning but a self-contradicting
/// command: `parse_golden` refused such a file, `check` fell back to the
/// unvalidated parse, found nothing to report, printed `0 errors, 0 warnings`
/// as its last line — the only line most readers act on — and then exited
/// saying the file "has 1 error(s) — see above", pointing at a report
/// containing none.
///
/// It is also the most likely fault in a file `init` wrote. Completing a stub
/// takes three uncommented lines (`[[case]]`, `query`, `expect`) and the
/// natural two-of-three edit — uncomment the case, write the query, forget the
/// expectation — lands exactly here. Like `contradictory_cases` this enumerates
/// every one of them, because `parse_golden` bails on the first and a file of
/// five half-edited stubs otherwise reports one.
pub fn unnamed_cases(cases: &[Case]) -> Vec<usize> {
    cases
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.is_negative() && !c.needs_several() && c.acceptable().is_empty())
        .map(|(i, _)| i + 1)
        .collect()
}

/// The fraction of a document title's content terms that the query repeats.
///
/// Above this, `check` warns. Chosen, not measured — there is no labelled set
/// of "echoing" queries to measure against — so the reasoning is the whole
/// justification and the number is a warning rather than an error:
///
///   * 0.6 requires a strict MAJORITY of the title: 2 of 3, 3 of 5, 4 of 6.
///   * 0.5 is too eager. A two-term title ("Postgres tuning") would be flagged
///     by any query naming its subject at all, and a query has to name its
///     subject to be a query.
///   * 1.0 is too lax: it only catches a verbatim echo of the whole title, and
///     the failure this is about — writing the query by reading the title —
///     usually drops one word.
///
/// EVERY LINE OF THAT REASONING ASSUMES A TITLE OF AT LEAST THREE CONTENT
/// TERMS, and the first version of this check did not notice. The argument
/// against 0.5 — "any query naming its subject would be flagged" — applies
/// verbatim to a ONE-term title at 0.6, because one shared term is 100% of it.
/// `Postgres`, `Sourdough`, `Monstera`, `Onboarding` and `README` are all one
/// content term, and the check warned about
/// `why did our postgres server run out of connections one night` against the
/// title `Postgres`, advising the user to "ask it the way you would if you had
/// forgotten what the note was called" — which cannot be done. The threshold
/// was not too low; the DENOMINATOR was too short. See `MIN_TITLE_TERMS`.
pub const TITLE_ECHO_THRESHOLD: f32 = 0.6;

/// Below this many content terms, a title is not judged by the ratio at all.
///
/// The ratio's denominator is the title's own length, so the scale it offers
/// gets coarser as titles get shorter: how much of a title you may repeat
/// before crossing 0.6 is 0% at one term, 50% at two, and 33% at three. At one
/// or two terms there is no room between "named the subject" and "copied the
/// title" — a query MUST name its subject, and for `Postgres` that is the whole
/// title. Warning there is a false positive by construction, and no threshold
/// fixes it because the two behaviours produce identical evidence.
///
/// Three is where a query can name the subject and still leave the title
/// unrepeated, so the ratio starts to carry information. This is a floor on
/// the TITLE, not on the query: a long title is still judged, however short
/// the query.
///
/// Short titles are not thereby unchecked — `VERBATIM_RUN` still applies to
/// them — but a run needs three terms too, so a one- or two-term title is in
/// practice exempt. That is the honest consequence: an echo of a two-word title
/// is not distinguishable from a question about its subject.
pub const MIN_TITLE_TERMS: usize = 3;

/// How many of a title's content terms, contiguous and in the title's order,
/// count as a verbatim copy however small a fraction of the title they are.
///
/// The ratio alone is blind to the most literal form of this defect: copying
/// the opening words of a long title. `sourdough starter hydration` is the
/// first three terms of `Sourdough starter hydration ratio experiments log`
/// and scores 0.50; `postgres connection pooler timeout` is the first four of
/// `Postgres connection pooler timeout diagnosis rollback runbook` and scores
/// 0.571. Both are under the line, both are the failure this check exists for,
/// and both were silent.
///
/// Three, not two. `connection pooling` is two contiguous terms of
/// `Connection pooling in production Postgres`, and it is also just the name of
/// the subject — the same ambiguity `MIN_TITLE_TERMS` describes, so the same
/// answer. That leaves two-term prefixes of long titles undetected, which is a
/// known and accepted hole rather than an oversight.
///
/// Contiguity is measured on ANALYZED terms, so the stopwords the analyzer drops
/// do not break a run: `connection pooling production` is a three-run of
/// `Connection pooling in production Postgres`. That is the right granularity —
/// dropping "in" is exactly the edit someone makes while copying a title.
pub const VERBATIM_RUN: usize = 3;

/// How much of `title` the query repeats, in [0,1].
///
/// Denominated on the TITLE, not on the union or on the query. The failure
/// being detected is "this query was written by copying the title", so the
/// question is what fraction of the title survived into the query. A Jaccard or
/// query-denominated score falls as the query gets longer, which would let a
/// wordy query that contains the entire title score low — the wrong way round.
///
/// Terms come from `pack::analyze::analyze`, the same tokenizer, stopword list
/// and Porter stemmer that produced every posting in `pack.fts`. That makes the
/// number mean something specific rather than being a bespoke word-overlap
/// heuristic: it is the fraction of the title's terms that BM25 would match the
/// query on. It also makes `repotting` and `repot` the same term, which a naive
/// split would miss and which is exactly how a title gets echoed in practice.
///
/// A title made entirely of stopwords ("How to do it") has no content terms and
/// scores 0.0 — no evidence of an echo — rather than dividing by zero or
/// treating an empty intersection over an empty set as a total match.
pub fn title_overlap(query: &str, title: &str) -> f32 {
    let title_terms = title_terms(title);
    if title_terms.is_empty() {
        return 0.0;
    }
    let q: HashSet<String> = analyze(query).into_iter().collect();
    let shared = title_terms.iter().filter(|t| q.contains(*t)).count();
    shared as f32 / title_terms.len() as f32
}

/// A title's DISTINCT content terms. The ratio's denominator, and the thing
/// `MIN_TITLE_TERMS` counts — so both read the same number and cannot disagree
/// about how long a title is.
pub fn title_terms(title: &str) -> Vec<String> {
    let mut terms: Vec<String> = analyze(title);
    terms.sort();
    terms.dedup();
    terms
}

/// The longest run of the title's content terms that appears contiguously, and
/// in the title's own order, inside the query.
///
/// Order matters and position does not: this is the longest common contiguous
/// subsequence of the two analyzed term SEQUENCES, so it finds a copied prefix,
/// a copied suffix, and a copied middle alike. Terms are compared after
/// stemming and stopword removal, which is what makes
/// `how do I repot my monstera` a two-run of `Repotting a monstera`.
pub fn verbatim_run(query: &str, title: &str) -> usize {
    let q = analyze(query);
    let t = analyze(title);
    if q.is_empty() || t.is_empty() {
        return 0;
    }
    // Rolling two rows of the standard LCS-substring table. `prev[j]` is the
    // run ending at query term i-1 and title term j-1.
    let mut prev = vec![0usize; t.len() + 1];
    let mut best = 0usize;
    for qt in &q {
        let mut cur = vec![0usize; t.len() + 1];
        for (j, tt) in t.iter().enumerate() {
            if qt == tt {
                cur[j + 1] = prev[j] + 1;
                best = best.max(cur[j + 1]);
            }
        }
        prev = cur;
    }
    best
}

#[derive(Debug, Clone, PartialEq)]
pub struct TitleEcho {
    /// 1-based case number.
    pub case: usize,
    pub query: String,
    pub uri: String,
    pub title: String,
    /// The fraction of the title's distinct content terms the query repeats.
    /// Reported even when it is not what triggered the warning, because a
    /// reader judging the warning needs both numbers.
    pub overlap: f32,
    /// The longest contiguous, in-order run of title terms inside the query.
    pub run: usize,
    /// Whether the RATIO is what fired: over the line AND on a title long
    /// enough for the ratio to mean anything. False at overlap 1.00 for a
    /// one-term title — see `MIN_TITLE_TERMS`.
    pub over_the_line: bool,
}

/// Every (case, target document) pair where the query looks written from the
/// title: it repeats at least `threshold` of the title's terms, or copies
/// `VERBATIM_RUN` of them contiguously.
///
/// TWO triggers, because one ratio cannot cover both shapes. The ratio catches
/// a query that takes most of a title's words in any order and misses a
/// verbatim copy of a long title's opening; the run catches the copy and says
/// nothing about a reworded echo. Either alone leaves a class of this defect
/// silent, and both were measured silent before they were both here.
///
/// Only the case's OWN targets are considered. A query that happens to overlap
/// some unrelated document's title is not testing string matching against the
/// thing it is scored on, so it is not this defect.
///
/// A case naming a uri the corpus does not contain is skipped here — that is
/// the missing-uri error's job, and inventing an empty title for it would score
/// 0.0 and read as "checked, fine".
pub fn title_echoes(
    cases: &[Case],
    titles: &HashMap<String, String>,
    threshold: f32,
) -> Vec<TitleEcho> {
    let mut out = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        if case.is_negative() {
            continue;
        }
        for uri in case.acceptable().iter().chain(&case.expect_all) {
            let Some(title) = titles.get(uri) else {
                continue;
            };
            let overlap = title_overlap(&case.query, title);
            let run = verbatim_run(&case.query, title);
            let over_the_line = title_terms(title).len() >= MIN_TITLE_TERMS && overlap >= threshold;
            if over_the_line || run >= VERBATIM_RUN {
                out.push(TitleEcho {
                    case: i + 1,
                    query: case.query.clone(),
                    uri: uri.clone(),
                    title: title.clone(),
                    overlap,
                    run,
                    over_the_line,
                });
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// The whole check, as one pure function.
// ---------------------------------------------------------------------------

fn quoted(q: &str) -> String {
    let short: String = q.chars().take(60).collect();
    if short.chars().count() < q.chars().count() {
        format!("`{short}...`")
    } else {
        format!("`{short}`")
    }
}

/// Run every check that `corpus` supports, and record the ones it does not.
pub fn check_cases(cases: &[Case], corpus: &CorpusView) -> Report {
    let negatives = cases.iter().filter(|c| c.is_negative()).count();
    let mut r = Report {
        cases: cases.len(),
        negatives,
        corpus_documents: corpus.docs().map(|d| d.len()),
        ..Default::default()
    };

    // 6. Blank queries. First, because every other per-case message quotes the
    //    query and a blank one quotes as ``.
    for n in blank_queries(cases) {
        r.problems.push(Problem::error(format!(
            "case {n}: the query is empty.\n\
             \x20       `rhebok bench` will embed the empty string, score the case against\n\
             \x20       whatever comes back, and fold the result into recall. It does not\n\
             \x20       reliably score as a miss — on a small corpus it scores as a HIT —\n\
             \x20       so the recall figure moves for a reason that has nothing to do\n\
             \x20       with retrieval."
        )));
    }

    // 2. Duplicates.
    for (q, ns) in duplicate_queries(cases) {
        let list = ns
            .iter()
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        r.problems.push(Problem::error(format!(
            "cases {list} ask the same question:\n\
             \x20         {}\n\
             \x20       Recall would weight that one question {n} times, while the case\n\
             \x20       count suggests breadth.",
            quoted(&q),
            n = ns.len()
        )));
    }

    // 7. Names nothing at all. `Case::validate`'s other arm, and the most
    //    likely partial edit of what `init` writes.
    for n in unnamed_cases(cases) {
        r.problems.push(Problem::error(format!(
            "case {n} names no document and does not say `expect_none = true`.\n\
             \x20       `rhebok bench` will not run at all: `parse_golden` refuses the whole\n\
             \x20       file for this. It refuses on the FIRST one, so fixing this case only\n\
             \x20       reveals the next — every one of them is listed here instead.\n\
             \x20       Add `expect = \"file:///...\"`, `expect_any = [\"file:///...\"]`,\n\
             \x20       `expect_all = [\"file:///...\", \"file:///...\"]`, or\n\
             \x20       `expect_none = true` if nothing in the corpus should answer it."
        )));
    }

    // 5. Both negative and named. Normally caught by `parse_golden`; this
    //    enumerates every one of them instead of the first.
    for n in contradictory_cases(cases) {
        r.problems.push(Problem::error(format!(
            "case {n} sets `expect_none = true` AND names a document.\n\
             \x20       A case either asserts that nothing matches, or lists what should —\n\
             \x20       never both, because its hits would belong to two classes at once."
        )));
    }

    for (i, case) in cases.iter().enumerate() {
        if let Some(fault) = case.several_fault() {
            r.problems
                .push(Problem::error(format!("case {} {fault}", i + 1)));
        }
    }

    // 1 and 3 both need the corpus.
    match corpus.docs() {
        None => {
            let reason = match corpus {
                CorpusView::Unavailable { reason } => reason.clone(),
                CorpusView::Enumerated(_) => unreachable!(),
            };
            r.skipped.push(format!(
                "the expected uris were NOT checked against the index, because the corpus\n\
                 \x20       could not be enumerated: {reason}\n\
                 \x20       A uri that is not in the index scores 0 forever and is\n\
                 \x20       indistinguishable from a retrieval miss."
            ));
            r.skipped.push(
                "no query was checked for echoing its target's title, for the same reason:\n\
                 \x20       titles come from the same enumeration."
                    .to_string(),
            );
        }
        Some(docs) => {
            let uris: Vec<String> = docs.iter().map(|d| d.uri.clone()).collect();
            for uri in missing_uris(cases, &uris) {
                r.problems.push(Problem::error(format!(
                    "a case names a document that is not in the index:\n\
                     \x20         {uri}\n\
                     \x20       It will score 0 forever, which looks exactly like a\n\
                     \x20       retrieval miss."
                )));
            }
            let titles: HashMap<String, String> = docs
                .iter()
                .map(|d| (d.uri.clone(), d.title.clone()))
                .collect();
            for e in title_echoes(cases, &titles, TITLE_ECHO_THRESHOLD) {
                // Which of the two triggers fired is the most useful sentence
                // in the message: a reader told "57%" about a warning cannot
                // see why 57% warned, and the answer is that the percentage is
                // not what caught it.
                let evidence = match (e.over_the_line, e.run >= VERBATIM_RUN) {
                    (true, true) => format!(
                        "It repeats {pct:.0}% of that title's content terms, over the \
                         {thr:.0}% line,\n\
                         \x20       and {run} of them run together in the title's own order.",
                        pct = e.overlap * 100.0,
                        thr = TITLE_ECHO_THRESHOLD * 100.0,
                        run = e.run,
                    ),
                    (true, false) => format!(
                        "It repeats {pct:.0}% of that title's content terms, over the \
                         {thr:.0}% line.",
                        pct = e.overlap * 100.0,
                        thr = TITLE_ECHO_THRESHOLD * 100.0,
                    ),
                    (false, true) => format!(
                        "{run} of the title's content terms run together in the query, in the\n\
                         \x20       title's own order — that much of it is copied verbatim. The \
                         ratio\n\
                         \x20       is only {pct:.0}%, under the {thr:.0}% line, so the percentage \
                         is not what\n\
                         \x20       caught this.",
                        run = e.run,
                        pct = e.overlap * 100.0,
                        thr = TITLE_ECHO_THRESHOLD * 100.0,
                    ),
                    // `title_echoes` emits nothing unless one of them fired.
                    (false, false) => unreachable!(),
                };
                r.problems.push(Problem::warning(format!(
                    "case {c} looks like it was written from its own target's title:\n\
                     \x20         query: {q}\n\
                     \x20         title: `{t}`\n\
                     \x20         uri:   {u}\n\
                     \x20       {evidence}\n\
                     \x20       A query that echoes a title tests string matching, not\n\
                     \x20       retrieval, and it will keep passing after a change that broke\n\
                     \x20       everything else. Ask it the way you would if you had forgotten\n\
                     \x20       what the note was called.",
                    c = e.case,
                    q = quoted(&e.query),
                    t = e.title,
                    u = e.uri,
                )));
            }
        }
    }

    // 0. No cases at all.
    //
    // Recorded as SKIPPED rather than as "nothing found", because every check
    // above ran over an empty list and found nothing — which is true, and is
    // not the same claim as "this set is clean". Left unrecorded it summarised
    // as `0 errors, 0 warnings` and exited 0: a clean bill of health for a file
    // that is not a golden set, which is this project's house failure mode with
    // the file in the role of the pipeline.
    //
    // The message must NOT name only the benign cause. Three faults land here
    // and the first version of this text described one of them, sending a user
    // whose file is misspelt or whose path is wrong to look for a commented-out
    // stub that is not there.
    if cases.is_empty() {
        r.skipped.push(
            "every per-case check, because this file holds NO CASES. Nothing was\n\
             \x20       examined, so nothing was cleared. Three different faults land here\n\
             \x20       and only the first is benign:\n\
             \x20         * `rhebok golden init` wrote this file and its seeded cases are\n\
             \x20           still commented out. Expected — uncomment a stub, write the\n\
             \x20           query, and run this again.\n\
             \x20         * the array header is misspelt. It is `[[case]]`, singular;\n\
             \x20           `[[cases]]` is an unrelated table that is parsed and ignored,\n\
             \x20           so a full file reads as an empty one.\n\
             \x20         * this is not your golden set. Check the path printed above, and\n\
             \x20           `RHEBOK_GOLDEN` if it is set — any valid TOML file at all reads\n\
             \x20           as a golden set with no cases.\n\
             \x20       `rhebok bench` refuses a file with no cases, so nothing downstream\n\
             \x20       will measure anything either."
                .to_string(),
        );
    }

    // 4. Enough negatives to calibrate.
    //
    // Not on an empty file. A set with no cases at all has exactly one problem
    // — it has no cases — and the SKIPPED note above says that; adding
    // "only 0 negative cases" underneath is a property of the empty set, not a
    // second fault, and it is the first thing a user sees after
    // `rhebok golden init`.
    if !cases.is_empty() && negatives < MIN_NEGATIVE_CASES {
        r.problems.push(Problem::warning(format!(
            "only {negatives} `expect_none` case(s); {MIN_NEGATIVE_CASES} is the floor.\n\
             \x20       Below it `rhebok bench` cannot calibrate the `[hook] threshold` at\n\
             \x20       all: `recommend_threshold` returns `TooFewNegatives`, keeps the\n\
             \x20       shipped default, and the trade-off table's \"negative cases\n\
             \x20       injected\" column is decided by one or two queries. The separator\n\
             \x20       is a MAXIMUM over the negative class, so one more negative case can\n\
             \x20       only move it up — with one case it is that query's outlier wearing\n\
             \x20       a calibration's clothes."
        )));
    }

    r
}

// ---------------------------------------------------------------------------
// Loading, including the fallback that lets every problem be reported at once.
// ---------------------------------------------------------------------------

/// Parse for checking: validated if it validates, unvalidated if it does not.
///
/// `parse_golden` is the shipped parser and its per-case rejection is the
/// message `bench` gives, so it runs first and its verdict is what a clean file
/// gets. But it bails on the FIRST malformed case, and `check` exists to hand
/// back the whole list. When it refuses on a case rather than on the TOML, the
/// file is still structurally a golden set, so it is re-parsed without
/// validation and every check runs over the result — `contradictory_cases` then
/// finds all of them.
///
/// A genuine TOML syntax error is not recoverable that way, so `parse_golden`'s
/// error is returned as-is.
pub fn load_cases(text: &str) -> Result<(Vec<Case>, Option<String>)> {
    match parse_golden(text) {
        Ok(g) => Ok((g.case, None)),
        Err(e) => match toml::from_str::<Golden>(text) {
            Ok(g) => Ok((g.case, Some(format!("{e:#}")))),
            Err(_) => Err(e),
        },
    }
}

// ---------------------------------------------------------------------------
// `rhebok golden check`
// ---------------------------------------------------------------------------

/// The exit decision: `Some(n)` means fail with `n` errors, `None` means pass.
///
/// Split out of `check` so it can be pinned at all. In `check` it sat between a
/// file read and a store open, so no test could reach it, and the arm that has
/// nothing to do with `Report` — the shipped parser's own refusal — was
/// therefore unpinned.
///
/// `unvalidated` carries `parse_golden`'s message when `check` fell back to an
/// unvalidated parse. That refusal is fatal on its own: `rhebok bench` will not
/// run on the file whatever this report says, so `check` must not exit 0 on it.
///
/// Since `check_cases` grew `unnamed_cases`, both of `Case::validate`'s arms
/// produce errors of their own, so the composition can no longer reach
/// `(0 errors, Some(refusal))` — that state is unreachable from `check`, and
/// the test below builds it directly rather than pretending otherwise. The arm
/// stays because it is the parser's verdict, not this module's, and a future
/// `validate` arm with no matching check here would otherwise exit 0 while
/// `bench` refuses the same file.
pub fn fatal_errors(report: &Report, unvalidated: Option<&str>) -> Option<usize> {
    let n = report.errors().max(usize::from(unvalidated.is_some()));
    if n > 0 {
        Some(n)
    } else {
        None
    }
}
