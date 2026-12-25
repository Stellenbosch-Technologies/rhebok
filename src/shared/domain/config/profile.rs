use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Hook,
    Mcp,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GraphExpansion {
    pub hops: u8,
    pub max_neighbors: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rerank {
    pub model: String,
    pub top_n: usize,
}

/// One detent on the speed slider. Adding a tier is data, not code.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub name: &'static str,
    pub candidates_k: usize,
    /// HNSW search effort, passed to `usearch`'s `change_expansion_search`
    /// by the pack's own vector search (`src/shared/infrastructure/pack/vectors.rs`).
    ///
    /// Left unset, lbug's `QUERY_VECTOR_INDEX` (since deleted) defaulted to
    /// 200. Measured on the live index (27k chunks): the call's cost was
    /// FLAT in `k` — 57ms at k=1, 58ms at k=100 — so this value, not the
    /// number of results, is what a vector query actually pays for. Top-20
    /// agreement against efs=800:
    ///
    /// ```text
    /// efs=10  81.4%    efs=50   97.1%    efs=200  99.3%
    /// efs=32  93.6%    efs=100  98.6%
    /// ```
    ///
    /// Must be >= `candidates_k`; below that the index cannot return the
    /// neighbours the tier asked for.
    pub efs: usize,
    pub bm25: bool,
    pub graph: Option<GraphExpansion>,
    /// LLM reranking. `None` in every shipped profile.
    ///
    /// Ollama has no rerank endpoint (`/api/rerank` returns 404 as of 0.32), so
    /// a true cross-encoder cannot be served, and the generative substitutes
    /// were measured as noise rather than signal: qwen3:0.6b answers "yes" to
    /// every query/passage pair, including a sourdough note against "how do we
    /// handle code review", while qwen3:4b rejected five of six chunks that
    /// scored 0.69-0.73 cosine. One promotes everything, the other rejects
    /// almost everything; neither ranks.
    ///
    /// Ordering by the cosine instead took thorough from 0.80 to 1.00 recall
    /// and 706ms to 137ms. The field stays so a real cross-encoder can be
    /// wired in when one can be served.
    pub rerank: Option<Rerank>,
    pub mmr_lambda: f32,
    /// Hard deadline. Stages check elapsed time and return early rather than overrun.
    /// Wall-clock ceiling for the whole search, embedding included.
    ///
    /// Every budget here is at least ~2x the measured warm floor of ~65ms
    /// (40ms fixed + 24ms embed). They used to sit much closer: tier 0 allowed
    /// 90ms against that 65ms floor, and the stage-gating tests recorded
    /// themselves failing under parallel load because of it. A ceiling that
    /// trips on a healthy machine is not a deadline, it is a source of silent
    /// degradation — the tier quietly stops doing what it advertises, and the
    /// only symptom is worse results.
    ///
    /// These are ceilings, not targets. A warm query at tier 1 still returns in
    /// roughly 65-90ms; the budget only binds when something is genuinely slow.
    pub budget_ms: u32,
}

impl Profile {
    pub fn time_left_ms(&self, elapsed_ms: u128) -> Option<u128> {
        (self.budget_ms != 0).then(|| u128::from(self.budget_ms).saturating_sub(elapsed_ms))
    }

    pub fn widest_budget(a: u32, b: u32) -> u32 {
        if a == 0 || b == 0 {
            0
        } else {
            a.max(b)
        }
    }

    pub fn tier(t: u8) -> Profile {
        // `qwen3-reranker:0.6b` does not exist in Ollama's registry — `ollama pull`
        // returns "file does not exist". The reranker degrades to input order on
        // failure by design, so tiers 3 and 4 silently did no reranking at all
        // while still paying the latency of trying.
        //
        // The scoring prompt is a yes/no relevance question, which any instruct
        // model answers. Measured on the relevant/irrelevant pair:
        //   qwen3:0.6b   -> "Yes" / "No."   (discriminates)
        //   llama3.2:1b  -> "No"  / "No."   (says no to everything)
        match t.min(4) {
            0 => Profile {
                name: "instant",
                candidates_k: 5,
                efs: 32,
                // Was `false`, on the reasoning that the latency tier should
                // pay for one signal only. That reasoning predates BM25 moving
                // onto the retrieval pack, and the measurement that followed
                // reads the other way: serving BM25 from the pack was worth
                // +0.05/+0.04/+0.03/+0.03 recall@5 at tiers 1-4, while tier 0
                // — the one tier where it stayed switched off — sat 0.10 below
                // the store (0.42 against 0.52) with no way to close it, since
                // BM25 cannot compensate where it is not run.
                //
                // Turning it on makes tier 0 run bm25 + fusion + measure + mmr
                // instead of stopping after `vector` (see `wants_more` in
                // `Retriever::run`). At `candidates_k: 5` those stages work over
                // a handful of hits, so the expected cost is small against this
                // tier's 150ms budget — but `budget_ms` is a BETWEEN-STAGE
                // checkpoint, not a cap on elapsed time, so total elapsed can
                // land past 150ms without anything degrading.
                //
                // UNVERIFIED as of this edit: no bench has been run against it.
                // Revert to `false` if recall@5 at tier 0 does not improve, or
                // if tier 0 latency regresses materially.
                bm25: true,
                graph: None,
                rerank: None,
                mmr_lambda: 1.0,
                budget_ms: 150,
            },
            1 => Profile {
                name: "fast",
                candidates_k: 20,
                efs: 50,
                bm25: true,
                graph: None,
                rerank: None,
                mmr_lambda: 0.7,
                budget_ms: 220,
            },
            2 => Profile {
                name: "balanced",
                candidates_k: 30,
                efs: 64,
                bm25: true,
                graph: Some(GraphExpansion {
                    hops: 1,
                    max_neighbors: 5,
                }),
                rerank: None,
                mmr_lambda: 0.7,
                budget_ms: 320,
            },
            3 => Profile {
                name: "thorough",
                candidates_k: 40,
                efs: 100,
                bm25: true,
                graph: Some(GraphExpansion {
                    hops: 1,
                    max_neighbors: 8,
                }),
                rerank: None,
                mmr_lambda: 0.6,
                budget_ms: 700,
            },
            _ => Profile {
                name: "exhaustive",
                candidates_k: 80,
                efs: 200,
                bm25: true,
                graph: Some(GraphExpansion {
                    hops: 2,
                    max_neighbors: 12,
                }),
                rerank: None,
                mmr_lambda: 0.7,
                budget_ms: 1600,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TierBudgets {
    #[serde(default = "shipped_budget::<0>")]
    pub instant: u32,
    #[serde(default = "shipped_budget::<1>")]
    pub fast: u32,
    #[serde(default = "shipped_budget::<2>")]
    pub balanced: u32,
    #[serde(default = "shipped_budget::<3>")]
    pub thorough: u32,
    #[serde(default = "shipped_budget::<4>")]
    pub exhaustive: u32,
}

fn shipped_budget<const TIER: u8>() -> u32 {
    Profile::tier(TIER).budget_ms
}

impl Default for TierBudgets {
    fn default() -> Self {
        TierBudgets {
            instant: shipped_budget::<0>(),
            fast: shipped_budget::<1>(),
            balanced: shipped_budget::<2>(),
            thorough: shipped_budget::<3>(),
            exhaustive: shipped_budget::<4>(),
        }
    }
}

impl TierBudgets {
    pub fn for_tier(&self, name: &str) -> Option<u32> {
        match name {
            "instant" => Some(self.instant),
            "fast" => Some(self.fast),
            "balanced" => Some(self.balanced),
            "thorough" => Some(self.thorough),
            "exhaustive" => Some(self.exhaustive),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::domain::config::Config;

    /// Measured warm floor for any search at all: ~40ms fixed + ~24ms embed.
    const WARM_FLOOR_MS: u32 = 65;

    #[test]
    fn a_surface_can_override_rare_word() {
        let c: Config =
            toml::from_str("[weights]\nrare_word = 0.25\n[hook.weights]\nrare_word = 0.5\n")
                .unwrap();
        assert_eq!(c.weights_for(Surface::Hook).rare_word, 0.5);
        assert_eq!(c.weights_for(Surface::Mcp).rare_word, 0.25);
    }

    #[test]
    fn tiers_increase_in_cost_monotonically() {
        let budgets: Vec<u32> = (0..=4).map(|t| Profile::tier(t).budget_ms).collect();
        for w in budgets.windows(2) {
            assert!(
                w[1] > w[0],
                "budgets must strictly increase, got {budgets:?}"
            );
        }
    }

    #[test]
    fn every_tier_budget_clears_the_measured_floor_with_room() {
        // This asserts the RULE, not a snapshot of the numbers. The previous
        // version pinned `[90, 130, 200, 450, 1200]` exactly, which meant it
        // could not notice that tier 0's 90ms sat only 25ms above the 65ms warm
        // floor — the margin the stage-gating tests recorded themselves failing
        // on under parallel load. A ceiling that trips on a healthy machine is
        // not a deadline; it is silent degradation with no symptom but worse
        // results.
        for tier in 0..=4u8 {
            let p = Profile::tier(tier);
            assert!(
                p.budget_ms >= WARM_FLOOR_MS * 2,
                "tier {tier} ({}) allows {}ms against a {WARM_FLOOR_MS}ms floor — \
                 under 2x, it will degrade on a busy machine rather than a slow query",
                p.name,
                p.budget_ms
            );
        }
    }

    #[test]
    fn tier_4_diversifies_no_harder_than_the_setting_that_kept_its_answers() {
        assert!(
            Profile::tier(4).mmr_lambda >= 0.7,
            "tier 4 mmr_lambda {} pushes answers out of the top 5",
            Profile::tier(4).mmr_lambda
        );
    }

    #[test]
    fn tier_0_runs_bm25_but_nothing_heavier() {
        // This test used to be `tier_0_is_vector_only` and asserted `!p.bm25`.
        // Tier 0 is the LATENCY tier, not the one-signal tier: what it must not
        // pay for is graph expansion (which forces a store open) and LLM
        // reranking (which is a network round trip per candidate). BM25 comes
        // off the mmapped pack over `candidates_k: 5` postings, and it is the
        // only thing that can close the measured 0.42-against-0.52 recall gap
        // that this tier carried for exactly as long as the flag was false.
        let p = Profile::tier(0);
        assert!(
            p.bm25,
            "tier 0 must run BM25: the only signal that can lift this tier's recall"
        );
        assert!(
            p.graph.is_none(),
            "graph expansion would force a store open"
        );
        assert!(p.rerank.is_none());
    }

    #[test]
    fn no_shipped_profile_enables_llm_reranking() {
        // Previously tiers 3 and 4 turned it on. It was measured as noise:
        // qwen3:0.6b answers "yes" to every query/passage pair, qwen3:4b
        // rejects most of them, and Ollama cannot serve a true cross-encoder
        // (no /api/rerank endpoint). Ordering by the cosine took thorough from
        // 0.80 to 1.00 recall at a fifth of the latency.
        //
        // The field remains, so a real cross-encoder can be wired in later —
        // this asserts that nothing ships with the LLM stand-in enabled.
        for tier in 0..=4u8 {
            assert!(
                Profile::tier(tier).rerank.is_none(),
                "tier {tier} must not enable LLM reranking"
            );
        }
    }

    #[test]
    fn a_tier_budget_override_changes_only_the_tier_it_names() {
        let c: Config = toml::from_str("[budget_ms]\nexhaustive = 4321\n").unwrap();
        assert_eq!(c.tier(4).budget_ms, 4321);
        assert_eq!(c.tier(9).budget_ms, 4321);
        for t in 0..=3 {
            assert_eq!(c.tier(t), Profile::tier(t), "tier {t}");
        }
        let mut shipped = Profile::tier(4);
        shipped.budget_ms = 4321;
        assert_eq!(c.tier(4), shipped);
    }

    #[test]
    fn a_surface_profile_carries_the_budget_override_of_its_tier() {
        let c: Config =
            toml::from_str("[mcp]\nquality = 4\n\n[budget_ms]\nexhaustive = 4321\nfast = 333\n")
                .unwrap();
        assert_eq!(c.profile_for(Surface::Mcp).budget_ms, 4321);
        assert_eq!(c.profile_for(Surface::Hook).budget_ms, 333);
        assert_eq!(Config::default().tier(4), Profile::tier(4));
    }

    #[test]
    fn a_zero_budget_never_runs_out_of_time() {
        let mut unlimited = Profile::tier(4);
        unlimited.budget_ms = 0;
        assert_eq!(unlimited.time_left_ms(u128::MAX), None);
        let fast = Profile::tier(1);
        assert_eq!(fast.time_left_ms(200), Some(20));
        assert_eq!(fast.time_left_ms(220), Some(0));
        assert_eq!(fast.time_left_ms(5000), Some(0));
    }

    #[test]
    fn the_widest_of_two_budgets_treats_zero_as_unlimited() {
        assert_eq!(Profile::widest_budget(220, 700), 700);
        assert_eq!(Profile::widest_budget(0, 700), 0);
        assert_eq!(Profile::widest_budget(220, 0), 0);
    }

    #[test]
    fn the_default_tier_budgets_are_the_shipped_ones() {
        let c = Config::default();
        for t in 0..=4 {
            assert_eq!(c.tier(t), Profile::tier(t), "tier {t}");
        }
        let partial: Config = toml::from_str("[budget_ms]\nexhaustive = 0\n").unwrap();
        for t in 0..=3 {
            assert_eq!(partial.tier(t), Profile::tier(t), "tier {t}");
        }
    }

    #[test]
    fn tiers_clamp_out_of_range_input() {
        assert_eq!(Profile::tier(9).budget_ms, Profile::tier(4).budget_ms);
    }

    #[test]
    fn default_surfaces_are_asymmetric() {
        let c = Config::default();
        assert_eq!(c.quality_for(Surface::Hook), 1, "hook defaults to `fast`");
        assert_eq!(
            c.quality_for(Surface::Mcp),
            3,
            "mcp tool defaults to `thorough`"
        );
        assert!(c.profile_for(Surface::Mcp).budget_ms > c.profile_for(Surface::Hook).budget_ms);
    }

    #[test]
    fn a_partial_surface_table_keeps_that_surface_default() {
        // The most natural override a user writes. A bare `u8` + serde(default)
        // would silently make this tier 0 (`instant`) instead of tier 1 (`fast`).
        let c: Config = toml::from_str("[hook]\nthreshold = 0.65\n").unwrap();
        assert_eq!(
            c.quality_for(Surface::Hook),
            1,
            "partial table must not collapse to tier 0"
        );
        assert_eq!(c.hook.threshold, 0.65);
        assert_eq!(
            c.quality_for(Surface::Mcp),
            3,
            "untouched surface keeps its default"
        );
    }

    #[test]
    fn a_partial_mcp_table_keeps_the_mcp_default_too() {
        // Same code path as `a_partial_surface_table_keeps_that_surface_default`,
        // exercised from the other surface — only `[hook]` was covered before,
        // and the two surfaces have different defaults (1 vs 3), so this is not
        // redundant with the hook-side test.
        let c: Config = toml::from_str("[mcp]\nthreshold = 0.30\n").unwrap();
        assert_eq!(
            c.quality_for(Surface::Mcp),
            3,
            "partial table must not collapse to tier 0"
        );
        assert_eq!(c.mcp.threshold, 0.30);
        assert_eq!(
            c.quality_for(Surface::Hook),
            1,
            "untouched surface keeps its default"
        );
    }

    #[test]
    fn an_explicit_quality_of_zero_is_honoured_not_treated_as_unset() {
        let c: Config = toml::from_str("[hook]\nquality = 0\n").unwrap();
        assert_eq!(c.quality_for(Surface::Hook), 0);
    }

    #[test]
    fn a_surface_weight_table_overrides_the_global_one() {
        let c: Config = toml::from_str(
            r#"
            [weights]
            transcript = 0.45

            [mcp.weights]
            transcript = 0.85
            "#,
        )
        .unwrap();
        assert_eq!(c.weights_for(Surface::Mcp).transcript, 0.85);
        assert_eq!(
            c.weights_for(Surface::Hook).transcript,
            0.45,
            "the surface that asked for nothing must not inherit the other's override"
        );
        assert_eq!(
            c.weights.transcript, 0.45,
            "and the global table itself is untouched — it still orders the CLI"
        );
    }

    #[test]
    fn a_surface_without_a_weight_table_falls_back_to_the_global_one() {
        let c: Config = toml::from_str(
            r#"
            [weights]
            transcript = 0.30
            web = 0.80
            "#,
        )
        .unwrap();
        for s in [Surface::Hook, Surface::Mcp] {
            assert_eq!(c.weights_for(s).transcript, 0.30);
            assert_eq!(c.weights_for(s).web, 0.80);
        }
    }

    #[test]
    fn a_partial_surface_weight_table_leaves_every_other_source_alone() {
        // The bug this shape exists to prevent, and one this codebase has
        // already shipped once in another table: a partial TOML table whose
        // unnamed fields collapse to a default — 0.0 for a bare `f32`, or 1.0
        // via `Weights`'s own serde defaults — silently undoing the global
        // table written two lines above it. Overriding the transcript weight
        // must override the transcript weight and nothing else.
        let c: Config = toml::from_str(
            r#"
            [weights]
            web = 0.80
            transcript = 0.30

            [mcp.weights]
            transcript = 0.85
            "#,
        )
        .unwrap();
        let w = c.weights_for(Surface::Mcp);
        assert_eq!(w.transcript, 0.85, "the named field is overridden");
        assert_eq!(
            w.web, 0.80,
            "an unnamed field keeps the GLOBAL value, not a default"
        );
        assert_eq!(w.markdown, 1.0);
        assert_eq!(w.pdf, 1.0);
        for (name, v) in [("markdown", w.markdown), ("pdf", w.pdf), ("web", w.web)] {
            assert!(v > 0.0, "{name} was zeroed by a partial table");
        }
    }

    #[test]
    fn the_mcp_weight_is_what_lets_a_strong_transcript_clear_a_gate_at_all() {
        // The arithmetic the per-surface split exists for. `relevance` is
        // weighted BEFORE the gate reads it, so the effective score is
        // cosine * weight. At the global 0.45 a transcript needs 1.56 to clear
        // the hook's 0.70 and 1.22 to clear the MCP's 0.55 — impossible, so a
        // transcript could never be injected or returned by an explicit search
        // no matter how plainly it was the answer.
        let c: Config = toml::from_str(
            r#"
            [weights]
            transcript = 0.45

            [mcp.weights]
            transcript = 0.85
            "#,
        )
        .unwrap();
        // A strong but entirely plausible cosine for this embedding model:
        // correct matches were measured at 0.727-0.864.
        let cosine = 0.85f32;

        let mcp = cosine * c.weights_for(Surface::Mcp).for_source("transcript");
        assert!(
            mcp >= c.surface(Surface::Mcp).threshold,
            "a 0.85 transcript must be able to clear the MCP gate: {mcp} < {}",
            c.surface(Surface::Mcp).threshold
        );

        let hook = cosine * c.weights_for(Surface::Hook).for_source("transcript");
        assert!(
            hook < c.surface(Surface::Hook).threshold,
            "the hook fires unasked and must stay strict: {hook} >= {}",
            c.surface(Surface::Hook).threshold
        );
    }

    #[test]
    fn config_parses_from_toml() {
        let c: Config = toml::from_str(
            r#"
            [hook]
            quality = 2
            [mcp]
            quality = 4
            [embed]
            model = "nomic-embed-text"
            dimensions = 768
            "#,
        )
        .unwrap();
        assert_eq!(c.quality_for(Surface::Hook), 2);
        assert_eq!(c.quality_for(Surface::Mcp), 4);
        assert_eq!(c.embed.dimensions, 768);
    }

    #[test]
    fn decay_ships_off_and_is_switched_on_from_its_own_table() {
        assert!(!Config::default().weights.decay.enabled);
        let c: Config = toml::from_str("[weights.decay]\nenabled = true\n").unwrap();
        assert!(c.weights.decay.enabled);
        assert_eq!(c.weights.decay.grace_days, 90.0);
        assert_eq!(c.weights_for(Surface::Hook).decay, c.weights.decay);
    }
}
