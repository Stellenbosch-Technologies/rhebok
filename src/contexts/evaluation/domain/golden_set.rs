use anyhow::Result;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct Golden {
    /// `default` so that a golden file with no `[[case]]` entries parses to an
    /// EMPTY set rather than failing deserialization.
    ///
    /// Without it, `run`'s own "no [[case]] entries — nothing to benchmark"
    /// bail below was unreachable: serde refused such a file first, with
    /// `missing field \`case\``, wrapped in "could not parse as TOML". A user
    /// who has a golden file and has not filled it in was told their TOML was
    /// malformed. It is not — it is empty, which is a different problem with a
    /// different fix, and `run` already had the right words for it.
    ///
    /// `rhebok golden init` makes this the common path: it writes every seeded
    /// case COMMENTED OUT on purpose (see `starter_set::starter_toml`), so the file
    /// it produces holds zero cases until the user fills one in.
    ///
    /// IT IS A TRADE, NOT A PURE FIX, and the losing half is worth stating.
    /// Without it, a file whose array header is misspelt `[[cases]]` failed
    /// deserialization with `missing field \`case\``: badly worded, but loud and
    /// located. With it, that file — and any other TOML document, including a
    /// `config.toml` reached by a wrong `RHEBOK_GOLDEN` — parses as a golden set
    /// holding no cases. `bench` still refuses it by name, but `golden check`
    /// summarised it as `0 errors, 0 warnings` and exited 0 until
    /// `golden_check::check_cases` learnt to record a zero-case file as SKIPPED. That
    /// record, not this attribute, is what keeps a file that is not a golden
    /// set from reading as a clean one.
    #[serde(default)]
    pub case: Vec<Case>,
    #[serde(default)]
    pub memory_case: Vec<MemoryCase>,
}

/// One golden case: a query, and what counts as answering it.
///
/// Four shapes, and the first is the only one that existed before:
///
/// ```toml
/// [[case]]                      # one acceptable answer
/// query = "..."
/// expect = "file:///notes/a.md"
///
/// [[case]]                      # several genuinely correct answers
/// query = "..."
/// expect_any = ["file:///notes/a.md", "file:///notes/b.md"]
///
/// [[case]]                      # nothing in the corpus should answer this
/// query = "..."
/// expect_none = true
///
/// [[case]]                      # one question that needs every one of these
/// query = "..."
/// expect_all = ["file:///notes/a.md", "file:///notes/b.md"]
/// ```
///
/// `expect` is retained rather than renamed because the live golden set is 196
/// cases in that shape; every field is `#[serde(default)]` so a file written
/// against the old schema parses byte-for-byte identically and scores the same.
///
/// The multi-answer form exists because scoring against ONE document counted
/// every other correct answer as a miss, so every recall figure this project
/// has published reads lower than the retriever actually performed. The
/// negative form exists because `expect` was a required `String`: a case that
/// should match nothing could not be written at all, which is why
/// `rhebok bench` has never had a clean class to calibrate the hook gate
/// against.
#[derive(Debug, Deserialize)]
pub struct Case {
    pub query: String,
    /// The single-answer form. Equivalent to a one-element `expect_any`.
    #[serde(default)]
    pub expect: Option<String>,
    /// Several acceptable documents; recall counts a hit if ANY appears in the
    /// top k.
    #[serde(default)]
    pub expect_any: Vec<String>,
    #[serde(default)]
    pub expect_all: Vec<String>,
    /// This query should match nothing. Feeds threshold calibration instead of
    /// recall.
    #[serde(default)]
    pub expect_none: bool,
    /// Documents that must NOT reach the prompt for this query. Scored against
    /// the GATED, budget-admitted list — the one the hook actually injects —
    /// while recall stays ungated (decision 2b), so no historical recall figure
    /// moves.
    #[serde(default)]
    pub expect_absent: Vec<String>,
    #[serde(default)]
    pub project: Option<String>,
}

impl Case {
    /// Every document that counts as answering this case, `expect` first.
    pub fn acceptable(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::with_capacity(1 + self.expect_any.len());
        if let Some(e) = &self.expect {
            out.push(e.clone());
        }
        for e in &self.expect_any {
            if !out.contains(e) {
                out.push(e.clone());
            }
        }
        out
    }

    /// A case asserting that nothing should match. It names no document, so it
    /// is exempt from the uri-existence guard and contributes nothing to
    /// recall — its hits are the irrelevant class the gate is calibrated on.
    pub fn is_negative(&self) -> bool {
        self.expect_none
    }

    pub fn needs_several(&self) -> bool {
        !self.expect_all.is_empty()
    }

    pub fn several_fault(&self) -> Option<&'static str> {
        if !self.needs_several() {
            return None;
        }
        if self.expect_none || !self.expect_absent.is_empty() || !self.acceptable().is_empty() {
            return Some(
                "mixes `expect_all` with another expectation. A case that needs several \
                 documents is scored in its own table, so it carries `expect_all` alone.",
            );
        }
        let distinct: std::collections::HashSet<&String> = self.expect_all.iter().collect();
        (distinct.len() < 2).then_some(
            "names fewer than two documents in `expect_all`. List at least two different \
             ones, or use `expect` for a question that one document answers.",
        )
    }

    /// A case is well-formed if it names at least one document OR declares
    /// itself negative, and never both. Silently accepting `expect_none = true`
    /// alongside an `expect` would make it ambiguous which class the case's
    /// hits belong to, and a case with neither would score 0 forever — the same
    /// failure the uri-existence guard exists to prevent.
    fn validate(&self, idx: usize) -> Result<()> {
        if let Some(fault) = self.several_fault() {
            anyhow::bail!("case {n} (`{q}`) {fault}", n = idx + 1, q = self.query);
        }
        if self.needs_several() {
            return Ok(());
        }
        if self.expect_none && !self.expect_absent.is_empty() {
            anyhow::bail!(
                "case {n} (`{q}`) sets `expect_none = true` and also names {c} \
                 `expect_absent` document(s). A negative case injects nothing to \
                 be absent FROM — use one or the other.",
                n = idx + 1,
                q = self.query,
                c = self.expect_absent.len()
            );
        }
        let named = self.acceptable();
        match (self.expect_none, named.is_empty()) {
            (true, true) | (false, false) => Ok(()),
            (true, false) => anyhow::bail!(
                "case {n} (`{q}`) sets `expect_none = true` and also names {c} document(s). \
                 A case either asserts that nothing matches, or lists what should — not both.",
                n = idx + 1,
                q = self.query,
                c = named.len()
            ),
            (false, true) => anyhow::bail!(
                "case {n} (`{q}`) names no document. Add `expect = \"file:///...\"`, \
                 `expect_any = [\"file:///...\"]`, `expect_all = [\"file:///...\", \
                 \"file:///...\"]`, or `expect_none = true`.",
                n = idx + 1,
                q = self.query
            ),
        }
    }
}

/// Parse a golden set and reject malformed cases before anything is measured.
pub fn parse_golden(text: &str) -> Result<Golden> {
    let golden: Golden = toml::from_str(text)?;
    for (i, case) in golden.case.iter().enumerate() {
        case.validate(i)?;
    }
    Ok(golden)
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct MemoryCase {
    pub kind: String,
    pub text: String,
    #[serde(default)]
    pub queries: Vec<String>,
    #[serde(default)]
    pub negatives: Vec<String>,
}

/// The cases recall is scored over: everything that names a document.
///
/// A negative case has no document to find, so counting it would move recall
/// for a reason that has nothing to do with retrieval quality — it would be a
/// guaranteed miss in the denominator. This is the selection `run` uses, so a
/// test that calls it is testing the shipped path rather than a copy of it.
pub fn positive_cases(cases: &[Case]) -> Vec<&Case> {
    cases
        .iter()
        .filter(|c| !c.is_negative() && !c.needs_several())
        .collect()
}

pub fn several_cases(cases: &[Case]) -> Vec<&Case> {
    cases.iter().filter(|c| c.needs_several()).collect()
}

/// Acceptable and `expect_absent` uris that are not in the corpus.
///
/// A golden case whose expected uri does not exist reports recall 0 forever and
/// looks identical to a genuine retrieval miss, so a typo is invisible. Negative
/// cases name nothing and are exempt — which is not a hole in the guard, since
/// there is no uri to typo.
///
/// `expect_absent` uris are checked here too, deliberately NOT by folding them
/// into `Case::acceptable()` — that would make recall count a document the
/// case asserts must NOT be retrieved, which inverts the metric. Without this,
/// a typo'd `expect_absent` uri can never be found in a hit list, so it reads
/// forever as `rank: None, injected: false` — indistinguishable from the
/// demotion this instrument exists to measure actually working.
pub fn missing_uris(cases: &[Case], indexed: &[String]) -> Vec<String> {
    let mut missing = Vec::new();
    for case in cases {
        for uri in case
            .acceptable()
            .iter()
            .chain(&case.expect_all)
            .chain(&case.expect_absent)
        {
            if !indexed.contains(uri) && !missing.contains(uri) {
                missing.push(uri.clone());
            }
        }
    }
    missing
}
