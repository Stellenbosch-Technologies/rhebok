/// One `expect_absent` document, at one tier, for one case.
///
/// Two fields rather than one, and that is the whole of decision 2's "option
/// B". `injected` is the pass/fail the feature exists for; `rank` keeps moving
/// after `injected` saturates, which is what lets a multiplier be read off a
/// curve instead of bisected against a boolean.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AbsentRow {
    pub query: String,
    pub uri: String,
    /// Survived BOTH the threshold and the token budget — i.e. the hook would
    /// have put it in the prompt.
    ///
    /// A close approximation, not exact: the real hook applies the relevance
    /// gate BEFORE MMR diversity selection (`retrieval/infrastructure/retriever/mod.rs`), while this
    /// filters `hits`, which is already the MMR-selected list. Pre-existing —
    /// `recall_at_k_gated` and the trade-off curve share the same
    /// approximation — and not fixed here.
    pub injected: bool,
    /// 1-indexed position in the UNGATED hit list. `None` means the document
    /// was not retrieved at all at this tier, which is a different fact from
    /// "retrieved and gated out" and must never be collapsed into it.
    pub rank: Option<usize>,
}

/// Recall over the first `k` distinct DOCUMENTS, not the first `k` chunks.
///
/// Retrieval returns chunks and a golden case names a document, so counting
/// raw positions measures the wrong thing: when four chunks of one document
/// fill the top five, only two documents can possibly match, and a run that
/// found the right document as chunks 1-4 scores the same as one that missed
/// it. Worse, it moves with candidate count — asking the vector index for 20
/// neighbours instead of 5 returns the TRUE nearest chunks, which cluster
/// inside a document, and measured 1.00 -> 0.40 on identical retrieval.
/// The metric was ranking chunk spread, not answer quality.
pub fn recall_at_k(retrieved: &[Vec<String>], expected: &[String], k: usize) -> f32 {
    let any: Vec<Vec<String>> = expected.iter().map(|e| vec![e.clone()]).collect();
    recall_at_k_any(retrieved, &any, k)
}

/// Recall where each case may have SEVERAL acceptable documents.
///
/// A hit is counted when ANY acceptable document appears within the first `k`
/// distinct documents. Scoring against a single `expect` counted every other
/// genuinely correct answer as a miss, which depressed every recall figure this
/// project has quoted; `recall_at_k` is now the one-element case of this
/// function, so the distinct-DOCUMENT rule above is shared rather than
/// duplicated.
pub fn recall_at_k_any(retrieved: &[Vec<String>], expected: &[Vec<String>], k: usize) -> f32 {
    if retrieved.is_empty() || expected.is_empty() {
        return 0.0;
    }
    let hits = retrieved
        .iter()
        .zip(expected)
        .filter(|(got, want)| {
            let mut seen: Vec<&String> = Vec::with_capacity(k);
            for uri in got.iter() {
                if !seen.contains(&uri) {
                    seen.push(uri);
                    if seen.len() > k {
                        break;
                    }
                }
                if want.contains(uri) {
                    return seen.len() <= k;
                }
            }
            false
        })
        .count();
    hits as f32 / expected.len() as f32
}

/// recall@5 as the gate would leave it: hits under `threshold` are dropped
/// before the first `k` DISTINCT documents are counted.
///
/// Shares `recall_at_k_any` rather than re-deriving the distinct-document rule,
/// so the gated column and the table above it cannot come to mean two different
/// things. See `TradeOffRow::recall_at_5` for why this is a lower bound.
pub fn recall_at_k_gated(
    ranked: &[Vec<(String, f32)>],
    expected: &[Vec<String>],
    k: usize,
    threshold: f32,
) -> f32 {
    let kept: Vec<Vec<String>> = ranked
        .iter()
        .map(|hits| {
            hits.iter()
                .filter(|(_, rel)| *rel >= threshold)
                .map(|(uri, _)| uri.clone())
                .collect()
        })
        .collect();
    recall_at_k_any(&kept, expected, k)
}
