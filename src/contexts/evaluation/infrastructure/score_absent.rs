use crate::contexts::evaluation::domain::recall::AbsentRow;
use crate::contexts::retrieval::budget;
use crate::shared::domain::hit::Hit;

/// Score one case's `expect_absent` documents against what the hook would
/// actually inject.
///
/// Pure, and extracted from `run`'s sweep so it can be unit-tested — the
/// commit that introduced it claimed this could only be checked on a live
/// run, which was wrong: the inputs are just hits, a threshold and a budget.
///
/// Decision 2/2b. ONE search, TWO views of it: recall reads `hits` ungated
/// exactly as it always has, and only this scoring applies the gate.
/// `admitted_by_budget` is the helper the hook itself reaches through
/// `build_context`, so "injected" cannot drift from what the hook means by
/// it.
pub(crate) fn score_absent(
    query: &str,
    hits: &[Hit],
    expect_absent: &[String],
    threshold: f32,
    max_tokens: usize,
) -> Vec<AbsentRow> {
    let kept: Vec<Hit> = hits
        .iter()
        .filter(|h| h.relevance.clears(threshold))
        .cloned()
        .collect();
    let admitted = budget::admitted_by_budget(&kept, max_tokens);
    let mut rows = Vec::with_capacity(expect_absent.len());
    for uri in expect_absent {
        rows.push(AbsentRow {
            query: query.to_string(),
            uri: uri.clone(),
            injected: kept[..admitted].iter().any(|h| &h.uri == uri),
            // UNGATED rank, 1-indexed. This is the half that keeps giving
            // signal after `injected` goes false.
            rank: hits.iter().position(|h| &h.uri == uri).map(|i| i + 1),
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::domain::hit::Hit;
    use crate::shared::domain::hit_builder::HitBuilder;

    /// Same fixture shape as the ranking tests — one field varies
    /// (`relevance`), everything else is fixed so the tie-break and gate logic
    /// under test are the only things that can move the assertion.
    fn hit(uri: &str, relevance: f32) -> Hit {
        HitBuilder::new(uri)
            .uri(uri)
            .text(&"x".repeat(50))
            .relevance(relevance)
            .build()
    }

    /// The commit that introduced `expect_absent` claimed its scoring could
    /// only be checked on a live run. It could not: the logic is pure, and
    /// this fixture proves it by putting the target BELOW the gate at ungated
    /// position 3 — a fact only visible if `rank` is read off the UNGATED hit
    /// list. Read it off the gated list instead (the mutation this test
    /// exists to catch) and the target has already been filtered out, so its
    /// position collapses to `None`.
    #[test]
    fn rank_is_read_from_the_ungated_list_not_the_gated_one() {
        let hits = vec![
            hit("file:///a.md", 0.90),      // kept, rank 1
            hit("file:///b.md", 0.80),      // kept, rank 2
            hit("file:///target.md", 0.50), // BELOW threshold, rank 3, ungated only
            hit("file:///d.md", 0.75),      // kept, rank 4
        ];
        let expect_absent = vec!["file:///target.md".to_string()];

        let rows = score_absent("q", &hits, &expect_absent, 0.70, 10_000);

        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].rank,
            Some(3),
            "rank must be the target's position in the UNGATED hit list"
        );
        assert!(
            !rows[0].injected,
            "the target's relevance is below the threshold, so it must not be injected"
        );
    }
}
