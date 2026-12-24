use crate::contexts::evaluation::domain::recall::recall_at_k_gated;
use crate::shared::domain::config::Config;

/// Everything one tier's trade-off curve is computed from.
///
/// A struct rather than five positional slices because they must all come from
/// the SAME tier: mixing the hit pool of one tier with the case bests of
/// another produces a curve that describes no configuration that exists.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GateSamples {
    /// Weighted relevance of every hit on a document a positive case accepts.
    pub answer_hits: Vec<f32>,
    /// Weighted relevance of every hit returned for an `expect_none` case.
    pub negative_hits: Vec<f32>,
    /// One value per positive case that retrieved an acceptable document: the
    /// best of them. Cases that retrieved none are absent, not zero — see
    /// `TradeOff::answer_cases`.
    pub answer_case_best: Vec<f32>,
    /// One value per negative case that returned anything at all: the best of
    /// those hits.
    pub negative_case_best: Vec<f32>,
    /// One entry per positive case, in the same order as the `expected` slice
    /// the curve is scored against: the documents this case returned, each
    /// with the weighted relevance the gate compares. Drives the recall column.
    pub ranked: Vec<Vec<(String, f32)>>,
}

/// One candidate threshold, and what it costs on each side of the gate.
///
/// Counted with `>=`, because that is exactly what the gate does —
/// `Retriever::run`'s `hits.retain(|h| h.relevance >= min_relevance)`. A row
/// computed with `>` would be wrong by the hits sitting on the boundary.
#[derive(Debug, Clone, PartialEq)]
pub struct TradeOffRow {
    pub threshold: f32,
    /// Hits returned for an `expect_none` case that this gate lets through.
    pub negative_hits_admitted: usize,
    /// Hits on a document a positive case accepts that this gate cuts.
    pub answer_hits_cut: usize,
    /// `expect_none` cases with at least one admitted hit — queries the hook
    /// would inject something into although the corpus answers nothing.
    pub negative_cases_injected: usize,
    /// Positive cases whose every acceptable hit is cut: retrieval found the
    /// answer and the gate threw all of it away.
    pub answer_cases_lost: usize,
    /// recall@5 with sub-threshold hits removed before the top five distinct
    /// documents are counted.
    ///
    /// An APPROXIMATION of what the shipped pipeline scores at this gate, and
    /// NOT a bound in either direction. `Retriever::search_gated` applies the
    /// gate BEFORE diversity selection, so MMR then picks from a different
    /// pool — and MMR's relevance term is a hit's RANK inside that pool, not
    /// its score, so a smaller pool renormalises every candidate and can change
    /// which ten survive. This column can only delete from the list MMR already
    /// chose.
    ///
    /// An earlier draft of this comment argued the difference could only run
    /// one way and called the column a lower bound. Measuring it settled that:
    /// against `search_gated` over eight gates on the live index it matched to
    /// four decimal places at seven of them and disagreed at one — gate 0.68,
    /// exact 0.7755 against 0.7908 here — which is the direction the
    /// lower-bound argument had ruled out. Close enough to read a curve from,
    /// not close enough to quote as the gated figure for a specific gate.
    pub recall_at_5: f32,
}

/// The curve, with the denominators it is read against.
///
/// The two units answer different questions and neither substitutes for the
/// other. HITS are what the gate compares, so they are the honest denominator
/// for "how much of each class does this admit". CASES are what a user
/// notices: an answer spread over four chunks loses nothing when its weakest
/// chunk is cut, and a negative case injects noise once however many of its
/// hits clear the bar.
#[derive(Debug, Clone, PartialEq)]
pub struct TradeOff {
    pub rows: Vec<TradeOffRow>,
    pub negative_hits: usize,
    pub answer_hits: usize,
    /// Negative cases that returned at least one hit. A case that returned
    /// nothing cannot be injected at any threshold, so counting it would put a
    /// constant in the denominator that no gate can move.
    pub negative_cases: usize,
    /// Positive cases that retrieved at least one acceptable document. A case
    /// whose answer was never retrieved is already lost before the gate sees
    /// it; including it would charge the threshold for a retrieval miss.
    pub answer_cases: usize,
}

/// The ladder of candidate gates the report walks.
///
/// Fine through 0.60-0.80, where every calibration this corpus has produced has
/// landed, and coarse outside it. The shipped default is spliced in if it is
/// ever moved off the ladder, so the report always carries a row for the gate
/// the user is actually running.
pub fn candidate_thresholds() -> Vec<f32> {
    let mut t = vec![
        0.50, 0.55, 0.60, 0.62, 0.64, 0.66, 0.68, 0.70, 0.72, 0.74, 0.76, 0.78, 0.80, 0.85, 0.90,
    ];
    let keep = Config::default().hook.threshold;
    if !t.iter().any(|x| (x - keep).abs() < 1e-6) {
        t.push(keep);
        t.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    }
    t
}

/// Price every candidate gate on both sides.
pub fn trade_off(s: &GateSamples, expected: &[Vec<String>], thresholds: &[f32]) -> TradeOff {
    let rows = thresholds
        .iter()
        .map(|&threshold| TradeOffRow {
            threshold,
            negative_hits_admitted: s.negative_hits.iter().filter(|&&x| x >= threshold).count(),
            answer_hits_cut: s.answer_hits.iter().filter(|&&x| x < threshold).count(),
            negative_cases_injected: s
                .negative_case_best
                .iter()
                .filter(|&&x| x >= threshold)
                .count(),
            answer_cases_lost: s
                .answer_case_best
                .iter()
                .filter(|&&x| x < threshold)
                .count(),
            recall_at_5: recall_at_k_gated(&s.ranked, expected, 5, threshold),
        })
        .collect();
    TradeOff {
        rows,
        negative_hits: s.negative_hits.len(),
        answer_hits: s.answer_hits.len(),
        negative_cases: s.negative_case_best.len(),
        answer_cases: s.answer_case_best.len(),
    }
}

pub(crate) fn pct(part: usize, whole: usize) -> String {
    if whole == 0 {
        return "   -".to_string();
    }
    format!("{:3.0}%", 100.0 * part as f64 / whole as f64)
}

/// The curve as a printable block. A function rather than inline `println!`s so
/// a test can read it without capturing stdout.
pub fn trade_off_table(t: &TradeOff) -> String {
    let mut s = String::from(
        "  gate   negative hits   negative cases     answer hits    answer cases   recall\n\
         \x20        admitted         injected            cut             lost         @5\n",
    );
    for r in &t.rows {
        s.push_str(&format!(
            "  {:.2}  {:>5}/{:<5}{}  {:>4}/{:<4}{}  {:>5}/{:<5}{}  {:>4}/{:<4}{}   {:>5.2}\n",
            r.threshold,
            r.negative_hits_admitted,
            t.negative_hits,
            pct(r.negative_hits_admitted, t.negative_hits),
            r.negative_cases_injected,
            t.negative_cases,
            pct(r.negative_cases_injected, t.negative_cases),
            r.answer_hits_cut,
            t.answer_hits,
            pct(r.answer_hits_cut, t.answer_hits),
            r.answer_cases_lost,
            t.answer_cases,
            pct(r.answer_cases_lost, t.answer_cases),
            r.recall_at_5,
        ));
    }
    s
}

/// The lowest gate on the ladder that admits no negative case at all.
/// `None` when no candidate reaches zero.
pub fn cheapest_clean_gate(t: &TradeOff) -> Option<&TradeOffRow> {
    t.rows.iter().find(|r| r.negative_cases_injected == 0)
}
