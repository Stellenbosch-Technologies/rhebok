use crate::contexts::evaluation::domain::first_result::FirstResultRow;
use crate::contexts::evaluation::domain::hubs::HubReport;
use crate::contexts::evaluation::domain::recall::AbsentRow;
use sha2::{Digest, Sha256};

pub const EXTRA_DOCUMENTS: usize = 3;

/// One row of the bench table, persisted so `rhebok dashboard` can show the
/// last run. Printing alone left the dashboard nothing to read.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BenchTier {
    pub tier: String,
    pub recall_at_5: f32,
    pub p50_ms: u64,
    pub p95_ms: u64,
    /// Per-case, never aggregated. The multiplier that removes the dead record
    /// from one case is the same multiplier applied to the cases that WANT it,
    /// and a mean would report that trade as a win.
    #[serde(default)]
    pub absent: Vec<AbsentRow>,
}

#[derive(Debug, Clone)]
pub struct MemoryOutcome {
    pub text: String,
    pub query: String,
    pub hit: bool,
    pub negative: bool,
    pub relevance: f32,
}

pub fn render_memory_section(rows: &[MemoryOutcome], gate: f32) -> String {
    let positives: Vec<&MemoryOutcome> = rows.iter().filter(|r| !r.negative).collect();
    let hits = positives.iter().filter(|r| r.hit).count();
    let highest_negative = rows
        .iter()
        .filter(|r| r.negative)
        .map(|r| r.relevance)
        .fold(0.0f32, f32::max);
    let mut s = format!("\nmemory cases (tier 1, hook gate {gate:.2})\n");
    s.push_str(&format!(
        "  {hits}/{} queries retrieved their memory\n",
        positives.len()
    ));
    s.push_str(&format!(
        "  highest negative relevance {highest_negative:.3}\n"
    ));
    for r in positives.iter().filter(|r| !r.hit) {
        s.push_str(&format!(
            "  miss  {:<44} best {:.3}\n",
            r.query, r.relevance
        ));
    }
    s
}

// ---------------------------------------------------------------------------
// Provenance: what a recall figure was measured against.
// ---------------------------------------------------------------------------

/// The three things that decide whether two bench runs mean the same thing.
///
/// A recall@5 figure is only interpretable against the golden set it was scored
/// on and the corpus it was scored over, and the printed table says neither.
/// The rule used to live in prose alone, and prose did not hold: the person who
/// wrote "recall figures from different corpus states are not comparable" into
/// CLAUDE.md presented two such numbers as a comparison the same morning.
///
/// Nothing here is a quality signal. It exists to answer one question — may
/// these two numbers be subtracted — and the answer is no far more often than
/// it looks.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Provenance {
    /// sha256 of the golden file's CONTENTS, not its path. The path is the same
    /// string across every edit of the live set, and `RHEBOK_GOLDEN` can point
    /// two runs at two different files, so the path distinguishes nothing.
    pub golden_sha256: String,
    /// Cases in the golden set, `expect_none` ones included.
    ///
    /// It cannot move without `golden_sha256` moving too, so it detects no
    /// change the hash misses — it is recorded because a pair of hexadecimal
    /// digests tells a reader THAT the set changed and nothing whatever about
    /// how, and "100 cases -> 120 cases" does.
    pub cases: usize,
    /// Documents in the corpus at the time of the run, or `None` when the store
    /// could not be counted.
    ///
    /// Absent, never zero. A fabricated count is worse than a missing one: two
    /// genuinely incomparable runs that both failed to count would compare
    /// equal at 0 documents and this whole check would wave them through, which
    /// is precisely the defect it exists to stop.
    pub documents: Option<i64>,
    /// Chunks in the corpus at the time of the run. `None` as above.
    pub chunks: Option<i64>,
    #[serde(default)]
    pub memories: Option<usize>,
    #[serde(default)]
    pub no_graph: Option<bool>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub keep_footprint: Option<bool>,
}

/// sha256 of a golden set's text, hex-encoded.
pub fn golden_sha256(text: &str) -> String {
    let mut h = Sha256::new();
    h.update(text.as_bytes());
    hex::encode(h.finalize())
}

/// What `bench-latest.json` holds: the table, and what produced it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BenchReport {
    /// `None` for a report written before provenance was recorded. That is a
    /// third state, distinct from both "no previous run" and "a previous run
    /// that matches" — the numbers exist and nothing is known about them — and
    /// collapsing it into either would either invent a comparison or discard a
    /// real one.
    #[serde(default)]
    pub provenance: Option<Provenance>,
    pub tiers: Vec<BenchTier>,
    #[serde(default)]
    pub several: Vec<SeveralRow>,
    #[serde(default)]
    pub first_results: Vec<FirstResultRow>,
    #[serde(default)]
    pub hubs: Option<HubReport>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SeveralRow {
    pub query: String,
    pub tier: String,
    pub missing_today: Vec<String>,
    pub missing_more_direct: Vec<String>,
    pub more_direct: usize,
    pub incomplete: bool,
}

pub fn render_several(rows: &[SeveralRow]) -> String {
    let mut tiers: Vec<&str> = Vec::new();
    for row in rows {
        if !tiers.contains(&row.tier.as_str()) {
            tiers.push(&row.tier);
        }
    }
    let count = |tier: &str, counted: fn(&SeveralRow) -> bool| {
        rows.iter().filter(|r| r.tier == tier && counted(r)).count()
    };
    let cases = tiers.first().map_or(0, |tier| count(tier, |_| true));
    let mut table = format!(
        "\nquestions that need several notes: every note found, of {cases}\n\
         {:<12} {:>10} {:>10}\n",
        "tier",
        "today",
        format!("+{EXTRA_DOCUMENTS} direct")
    );
    for &tier in &tiers {
        let today = count(tier, |r| r.missing_today.is_empty());
        let more = count(tier, |r| r.missing_more_direct.is_empty());
        table.push_str(&format!("{tier:<12} {today:>10} {more:>10}\n"));
    }
    table.push_str(
        "  gated as rhebok_search_knowledge gates; `today` is what it returns now, and\n  \
         the next column adds the next documents in the ranking, below the gate or not.\n",
    );
    for tier in tiers {
        let incomplete = count(tier, |r| r.incomplete);
        if incomplete > 0 {
            table.push_str(&format!(
                "  WARNING {tier}: {incomplete} of {cases} searches did not finish, so a miss may be lost time\n"
            ));
        }
        let short = count(tier, |r| r.more_direct < EXTRA_DOCUMENTS);
        if short > 0 {
            table.push_str(&format!(
                "  WARNING {tier}: {short} of {cases} questions had fewer than {EXTRA_DOCUMENTS} more documents to add\n"
            ));
        }
    }
    table
}
