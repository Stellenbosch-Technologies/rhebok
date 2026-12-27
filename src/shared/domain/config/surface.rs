use crate::shared::domain::config::profile::Surface;
use crate::shared::domain::config::weights::WeightOverrides;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SurfaceConfig {
    /// `None` means "not configured" — resolved per-surface by `Config::quality_for`.
    ///
    /// This MUST NOT be a bare `u8`. `#[serde(default)]` on a `u8` yields 0
    /// (`instant`), and the `default_hook`/`default_mcp` functions only apply when
    /// the WHOLE table is absent. So a partial table — the most natural way to
    /// write an override:
    ///     [hook]
    ///     threshold = 0.65
    /// would silently drop retrieval to tier 0 with no indication why.
    #[serde(default)]
    pub quality: Option<u8>,
    /// Minimum `relevance` (cosine, [0,1]) for a chunk to be injected — never
    /// `score`, which is an RRF rank value. Calibrated by `rhebok bench`.
    #[serde(default = "default_threshold")]
    pub threshold: f32,
    #[serde(default = "default_max_tokens")]
    pub max_tokens: usize,
    /// This surface's overrides of the global `[weights]` table, written as
    /// `[hook.weights]` / `[mcp.weights]`. Resolved by `Config::weights_for`;
    /// an empty one means "whatever the global table says".
    #[serde(default)]
    pub weights: WeightOverrides,
}

/// Measured, not guessed. Modern embedding models have a high cosine baseline —
/// unrelated text does not score near zero. Against a three-note corpus with
/// `qwen3-embedding:0.6b`:
///
/// ```text
/// query                                 correct match   irrelevant floor
/// "why did the pooler drop sessions"        0.864            0.606
/// "how do I bake bread"                     0.727            0.581
/// "explain borrow checker rules"            0.789            0.592
/// "what is the capital of France"           (none)           0.600
/// ```
///
/// At 0.55 every hit cleared the gate, so the hook injected two unrelated notes
/// on a question about France. That was four hand-checked queries, and 0.70 was
/// chosen on them.
///
/// 0.70 was then MEASURED and found expensive. `rhebok bench`'s trade-off curve,
/// over 222 golden cases at 650 documents, prices it at 31 of 172 answer cases
/// cut — 18% — taking gated recall@5 from 0.87 to 0.71 at the hook's tier. The
/// negative side that argued for a high gate did not survive inspection: with
/// the queries' own authoring transcripts excluded, the entire non-leaked
/// negative class is ONE document (0.708), and that one clears
/// 0.70 anyway. Lowering to 0.66 therefore admits no false positive that 0.70
/// was already admitting, and recovers 27 of the 31 lost cases.
///
/// The gate is COUPLED to `[weights] transcript`, which is why this number
/// cannot be tuned alone. Both decide how readily a transcript is injected, and
/// lowering the gate has the same direction as raising that weight. Measured on
/// the live index, injected chunks per query (notes / transcripts): 0.70 gives
/// 2.52 / 0.22, 0.66 gives 2.72 / 0.85, 0.64 gives 2.73 / 1.32. So lowering
/// mostly buys TRANSCRIPTS, roughly three per extra note. 0.66 is chosen
/// because 0.85 per query still sits well under the ~2.1 at which transcripts
/// crowd out notes, while coverage improves where it matters: of 60 positive
/// queries, 8 injected nothing at all at 0.70 and 3 do at 0.66.
///
/// Model-dependent. `rhebok bench` calibrates it against the user's own corpus.
fn default_threshold() -> f32 {
    0.66
}

fn default_max_tokens() -> usize {
    1500
}

pub const MCP_TRANSCRIPT_WEIGHT: f32 = 0.85;

pub(crate) fn shipped_surface_overrides(s: Surface) -> WeightOverrides {
    match s {
        Surface::Hook => WeightOverrides::default(),
        Surface::Mcp => WeightOverrides {
            transcript: Some(MCP_TRANSCRIPT_WEIGHT),
            ..WeightOverrides::default()
        },
    }
}

// `quality: None` here deliberately: the per-surface default lives in exactly one
// place, `Config::quality_for`, so a partial table and an absent table behave
// identically.
pub(crate) fn default_hook() -> SurfaceConfig {
    SurfaceConfig {
        quality: None,
        threshold: default_threshold(),
        max_tokens: default_max_tokens(),
        weights: WeightOverrides::default(),
    }
}

pub(crate) fn default_mcp() -> SurfaceConfig {
    // Deliberately more permissive than the hook: Claude called this on purpose
    // and wants a ranked list, while the hook fires unasked on every prompt and
    // must stay quiet unless something genuinely matches. 0.55 sits just under
    // the measured irrelevant floor (~0.565-0.67), so an explicit search still
    // returns ranked results rather than an empty response.
    SurfaceConfig {
        quality: None,
        threshold: 0.55,
        max_tokens: 4000,
        weights: WeightOverrides::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::domain::config::Config;

    #[test]
    fn the_shipped_defaults_keep_the_hook_on_the_global_table_and_let_mcp_admit_transcripts() {
        // The new field must be invisible until someone writes it. `Weights`
        // is the only thing `Retriever` ever sees, so if this drifts, every
        // calibrated threshold in the codebase is being compared against a
        // scale that moved under it.
        let empty: Config = toml::from_str("").unwrap();
        for c in [Config::default(), empty] {
            for s in [Surface::Hook, Surface::Mcp] {
                let w = c.weights_for(s);
                let shipped_transcript = match s {
                    Surface::Hook => 0.45,
                    Surface::Mcp => super::MCP_TRANSCRIPT_WEIGHT,
                };
                assert_eq!(w.transcript, shipped_transcript, "{s:?}");
                assert_eq!(c.weights.transcript, 0.45);
                assert_eq!(w.markdown, 1.0);
                assert_eq!(w.pdf, 1.0);
                assert_eq!(w.web, 1.0);
            }
        }
    }

    #[test]
    fn a_global_transcript_weight_someone_changed_reaches_mcp_but_the_shipped_one_does_not() {
        let changed: Config = toml::from_str("[weights]\ntranscript = 0.60\n").unwrap();
        assert_eq!(changed.weights_for(Surface::Mcp).transcript, 0.60);
        assert_eq!(changed.weights_for(Surface::Hook).transcript, 0.60);

        let surface_table_only: Config = toml::from_str("[mcp]\nquality = 2\n").unwrap();
        assert_eq!(
            surface_table_only.weights_for(Surface::Mcp).transcript,
            super::MCP_TRANSCRIPT_WEIGHT
        );
        assert_eq!(
            surface_table_only.weights_for(Surface::Hook).transcript,
            0.45
        );

        let explicit: Config =
            toml::from_str("[weights]\nweb = 0.8\n[mcp.weights]\ntranscript = 0.50\n").unwrap();
        assert_eq!(explicit.weights_for(Surface::Mcp).transcript, 0.50);
        assert_eq!(explicit.weights_for(Surface::Mcp).web, 0.8);
    }
}
