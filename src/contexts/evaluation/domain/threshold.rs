use crate::shared::domain::config::Config;

/// Midpoint between the weakest relevant score and the strongest irrelevant one.
///
/// When the classes overlap there is no clean separator, so this falls back to
/// the shipped hook default. It used to fall back to 0.55, described as
/// "conservative" — but 0.55 sits BELOW the measured irrelevant floor of
/// roughly 0.565-0.669, which is the one value `config.rs` documents as
/// admitting unrelated notes. The overlap case is exactly when the corpus has
/// told you nothing, so the answer has to be "keep the default", not "drop the
/// gate under the noise".
pub fn suggest_threshold(relevant: &[f32], irrelevant: &[f32]) -> f32 {
    let min_rel = relevant.iter().cloned().fold(f32::INFINITY, f32::min);
    let max_irr = irrelevant.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    if min_rel.is_finite() && max_irr.is_finite() && min_rel > max_irr {
        (min_rel + max_irr) / 2.0
    } else {
        Config::default().hook.threshold
    }
}

/// Whether the two classes separated cleanly at all. When they do not, the
/// suggested number is a fallback, and saying so is the difference between a
/// measurement and a guess wearing two decimal places.
pub fn separated_cleanly(relevant: &[f32], irrelevant: &[f32]) -> bool {
    let min_rel = relevant.iter().cloned().fold(f32::INFINITY, f32::min);
    let max_irr = irrelevant.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    min_rel.is_finite() && max_irr.is_finite() && min_rel > max_irr
}

/// How many negative cases it takes before a recommendation is a measurement.
///
/// The separator is `max(irrelevant)` — a MAXIMUM, so it is decided by the
/// single worst case in the set, and one more negative case can only move it
/// upward. With one or two such cases the number is that one query's outlier
/// dressed as a calibration; the gate it would set is not supported by
/// anything. Five is not derived from this corpus — nothing has ever measured
/// it, because until now the schema could not express a negative case at all —
/// it is a floor chosen to be plainly too small to be a coincidence and plainly
/// cheap to reach. It is a lower bound on honesty, not a sufficiency claim: the
/// report prints the count so the reader can judge.
pub const MIN_NEGATIVE_CASES: usize = 5;

/// What the negative cases actually support.
#[derive(Debug, PartialEq)]
pub enum Recommendation {
    /// The relevant class sits entirely above every hit for a query that should
    /// match nothing. This is the only variant that is a measurement.
    Calibrated {
        threshold: f32,
        min_relevant: f32,
        max_negative: f32,
        negative_cases: usize,
    },
    /// Enough negative cases, but a query that should match nothing still
    /// scored as high as a real answer. Keep the shipped default.
    Overlapping {
        keep: f32,
        min_relevant: f32,
        max_negative: f32,
        negative_cases: usize,
    },
    /// Too few negative cases to say anything. Keep the shipped default and say
    /// so, rather than deriving two decimal places from one query.
    TooFewNegatives { keep: f32, negative_cases: usize },
}

/// Recommend a hook threshold from the negative cases.
///
/// `relevant` are the scores of hits that answered a positive case; `negative`
/// are the scores of every hit returned for a case declaring `expect_none`.
/// That second class is the point: the old calibration called every non-target
/// hit of a positive case "irrelevant", and in a vault that cross-links on
/// purpose most of those are still on topic, so the classes overlapped by
/// construction and no number could ever come out. A query that should match
/// nothing has no such ambiguity.
pub fn recommend_threshold(
    relevant: &[f32],
    negative: &[f32],
    negative_cases: usize,
) -> Recommendation {
    let keep = Config::default().hook.threshold;
    if negative_cases < MIN_NEGATIVE_CASES {
        return Recommendation::TooFewNegatives {
            keep,
            negative_cases,
        };
    }
    let min_relevant = relevant.iter().cloned().fold(f32::INFINITY, f32::min);
    let max_negative = negative.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    if !min_relevant.is_finite() || !max_negative.is_finite() {
        // Enough negative cases, but one class produced no hits at all. Nothing
        // to compare, so nothing to recommend.
        return Recommendation::TooFewNegatives {
            keep,
            negative_cases,
        };
    }
    if min_relevant > max_negative {
        Recommendation::Calibrated {
            threshold: (min_relevant + max_negative) / 2.0,
            min_relevant,
            max_negative,
            negative_cases,
        }
    } else {
        Recommendation::Overlapping {
            keep,
            min_relevant,
            max_negative,
            negative_cases,
        }
    }
}

// ---------------------------------------------------------------------------
// What the gate is actually separating, and what each candidate costs.
//
// `Recommendation` above answers ONE question — do the two classes separate —
// and on a cross-linked corpus the answer is always no, so it reports a
// minimum, a maximum, and no number to ship. Those two figures are single
// samples out of hundreds per class: they say where the tails end and nothing
// about where the mass sits, which is the only thing choosing a gate depends
// on. Everything below describes the same two pools instead of reducing them,
// and then prices every candidate on BOTH sides at once.
// ---------------------------------------------------------------------------

/// Nearest-rank percentiles of one class's weighted `relevance`.
#[derive(Debug, Clone, PartialEq)]
pub struct Spread {
    pub n: usize,
    pub min: f32,
    pub p10: f32,
    pub p25: f32,
    pub p50: f32,
    pub p75: f32,
    pub p90: f32,
    pub max: f32,
}

/// Nearest-rank percentile of an ASCENDING-sorted slice.
///
/// Nearest-rank rather than interpolated, and that is the point: every value
/// this returns is a relevance some hit actually had, so every row of the
/// distribution is a number the gate could really have been compared against.
/// An interpolated p90 is a value no hit ever scored.
///
/// `q` is clamped, so 0.0 is the minimum and 1.0 the maximum — the same two
/// numbers `recommend_threshold` reports, now as the ends of a shape rather
/// than as the whole of one.
pub fn percentile(sorted: &[f32], q: f64) -> Option<f32> {
    if sorted.is_empty() {
        return None;
    }
    let n = sorted.len();
    let rank = (q.clamp(0.0, 1.0) * n as f64).ceil() as usize;
    Some(sorted[rank.saturating_sub(1).min(n - 1)])
}

/// Sort a copy and read the seven percentiles off it.
pub fn spread(values: &[f32]) -> Option<Spread> {
    if values.is_empty() {
        return None;
    }
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    Some(Spread {
        n: v.len(),
        min: percentile(&v, 0.00)?,
        p10: percentile(&v, 0.10)?,
        p25: percentile(&v, 0.25)?,
        p50: percentile(&v, 0.50)?,
        p75: percentile(&v, 0.75)?,
        p90: percentile(&v, 0.90)?,
        max: percentile(&v, 1.00)?,
    })
}

/// One tier's contribution to the pooled calibration classes.
///
/// `recommend_threshold` pools all five tiers into one `min_relevant` and one
/// `max_negative`, so either extreme may come from a tier the hook never runs —
/// and on this corpus the answer floor does exactly that. Nothing in the report
/// used to say so, and a gate justified by a tier nobody queries is not
/// calibrated against anything.
#[derive(Debug, Clone, PartialEq)]
pub struct TierClasses {
    pub tier: String,
    pub answer_hits: usize,
    pub min_answer: Option<f32>,
    pub negative_hits: usize,
    pub max_negative: Option<f32>,
}
