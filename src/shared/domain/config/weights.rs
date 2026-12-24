use crate::shared::domain::lifecycle;
use serde::{Deserialize, Serialize};

/// How much each kind of source counts when ORDERING results.
///
/// Not all relevance is equal authority. A session transcript that discusses a
/// note is genuinely similar to a query about that note — and is still the
/// wrong answer, because the note is the source of truth and the transcript is
/// a conversation about it. Measured on a small golden set: adding a few
/// hundred transcripts to a small vault took recall from 0.94 to 0.71, and the hits
/// displacing the notes were sessions where those very notes were discussed.
///
/// This multiplies `relevance` ITSELF, which is the gate's input as well as the
/// sort key — see the long note in `Retriever::run` for why the two
/// must not disagree. A weight therefore decides both who goes first AND who
/// qualifies at all, which is why the number a surface uses is a per-surface
/// decision: `Config::weights_for`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Weights {
    #[serde(default = "one")]
    pub markdown: f32,
    #[serde(default = "one")]
    pub pdf: f32,
    #[serde(default = "one")]
    pub web: f32,
    /// Below 1.0 by default: see the note above on authority.
    #[serde(default = "default_transcript_weight")]
    pub transcript: f32,
    #[serde(default = "one")]
    pub memory: f32,
    /// How much inbound-link count can lift a document. OFF by default.
    ///
    /// Opt-in, because link structure is only a signal where linking is an
    /// actual practice. Measured on one vault: 46% of notes had no inbound
    /// wikilink at all, and transcripts have none by construction — so applied
    /// blindly this scores most of the corpus on a property it cannot have.
    ///
    /// It is a BOUNDED LIFT, never a penalty: an unlinked document keeps a
    /// multiplier of exactly 1.0, and the most-linked one reaches
    /// `1.0 + authority`. Being unlinked is not the same as being unimportant,
    /// and a formulation that drove unlinked notes toward zero would bury the
    /// leaves of the graph, which are usually where the answers are.
    #[serde(default)]
    pub authority: f32,
    #[serde(default)]
    pub rare_word: f32,
    /// Lifecycle multipliers. All four ship at 1.0.
    ///
    /// `current`, `investigating` and `proposed` must stay at 1.0: most notes
    /// carry no `status:` at all and land on `Proposed`, so anything below 1.0
    /// there demotes the whole corpus relative to a handful of decision records.
    ///
    /// `superseded` shipped at 0.88 from 2026-09-05, inside a window measured on
    /// qwen3 (`0.880 < m < 0.889`): low enough to keep a superseded record under
    /// the hook gate for a present-tense question, high enough to keep it in the
    /// top five for a question about its history. On embeddinggemma-2 that
    /// window does not exist. Measured 2026-12-12 at tier 4 on a 21,855-chunk
    /// corpus, gate 0.82, 8 present-tense and 8 history questions over two
    /// superseded ADRs, identical over three runs:
    ///
    ///   m       present: injected    history: top 5
    ///   0.88          0/8                 0/8
    ///   0.95          0/8                 1/8
    ///   0.985         5/8                 5/8
    ///   1.0           7/8                 8/8
    ///
    /// Gemma scores nearly every relevant chunk between about 0.84 and 0.93, so
    /// any demotion large enough to clear the gate also pushes the record under
    /// ten others. A demotion cannot tell the two questions apart; the reader
    /// can, once it is told. Every surface that shows a hit now labels a
    /// superseded one with its replacement (`budget::superseded_label`), so the
    /// record is no longer hidden and 1.0 is the default. Lower it to hide
    /// superseded records again, at the cost of history questions.
    #[serde(default = "one")]
    pub current: f32,
    #[serde(default = "one")]
    pub investigating: f32,
    #[serde(default = "one")]
    pub proposed: f32,
    #[serde(default = "one")]
    pub superseded: f32,
    #[serde(default)]
    pub decay: Decay,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Decay {
    pub enabled: bool,
    pub grace_days: f32,
    pub half_life_days: f32,
    pub floor: f32,
}

impl Default for Decay {
    fn default() -> Self {
        Self {
            enabled: false,
            grace_days: 90.0,
            half_life_days: 100.0,
            floor: 0.1,
        }
    }
}

impl Weights {
    /// This table with `o`'s named fields replacing theirs, field by field.
    pub(crate) fn overridden_by(&self, o: &WeightOverrides) -> Weights {
        Weights {
            markdown: o.markdown.unwrap_or(self.markdown),
            pdf: o.pdf.unwrap_or(self.pdf),
            web: o.web.unwrap_or(self.web),
            transcript: o.transcript.unwrap_or(self.transcript),
            memory: o.memory.unwrap_or(self.memory),
            authority: o.authority.unwrap_or(self.authority),
            rare_word: o.rare_word.unwrap_or(self.rare_word),
            current: o.current.unwrap_or(self.current),
            investigating: o.investigating.unwrap_or(self.investigating),
            proposed: o.proposed.unwrap_or(self.proposed),
            superseded: o.superseded.unwrap_or(self.superseded),
            decay: self.decay,
        }
    }

    /// Multiplier for a document's lifecycle position. Exactly 1.0 for
    /// `Current`, so a pack with no status file — every row `Current` — is
    /// bit-identical in ranking to one that never had the feature.
    pub fn lifecycle_weight(&self, lc: lifecycle::Lifecycle) -> f32 {
        use crate::shared::domain::lifecycle::Lifecycle;
        match lc {
            Lifecycle::Current => self.current,
            Lifecycle::Investigating => self.investigating,
            Lifecycle::Proposed => self.proposed,
            Lifecycle::Superseded => self.superseded,
        }
    }

    /// Multiplier for a document with `inbound` links, where `max_inbound` is
    /// the most any document in the corpus has.
    ///
    /// Returns exactly 1.0 when authority is off, when nothing is linked, or
    /// when this document has no inbound links — so enabling it can only ever
    /// lift the well-linked, never demote the rest.
    pub fn authority_lift(&self, inbound: u32, max_inbound: u32) -> f32 {
        if self.authority <= 0.0 || max_inbound == 0 || inbound == 0 {
            return 1.0;
        }
        1.0 + self.authority * (inbound as f32 / max_inbound as f32)
    }

    pub fn decay_weight(&self, source_type: &str, last_used: Option<i64>, now: i64) -> f32 {
        if !self.decay.enabled || source_type != "transcript" {
            return 1.0;
        }
        let Some(last) = last_used else {
            return 1.0;
        };
        let past_grace = (now - last) as f32 / 86_400.0 - self.decay.grace_days;
        if past_grace <= 0.0 {
            return 1.0;
        }
        0.5f32
            .powf(past_grace / self.decay.half_life_days)
            .max(self.decay.floor)
    }

    pub fn for_source(&self, source_type: &str) -> f32 {
        match source_type {
            "pdf" => self.pdf,
            "web" => self.web,
            "transcript" => self.transcript,
            "memory" => self.memory,
            _ => self.markdown,
        }
    }
}

/// A surface's overrides of [`Weights`]. Only the fields that surface's table
/// actually names are applied; every other source type keeps whatever the
/// global `[weights]` table resolved to.
///
/// This MUST NOT be a plain `Weights`, for the same reason `quality` above is
/// not a bare `u8`. `Weights` fills its unset fields from `serde(default)`, so
/// the natural override —
///
/// ```toml
/// [mcp.weights]
/// transcript = 0.85
/// ```
///
/// — would also silently reset markdown, pdf and web to 1.0, discarding a
/// global `web = 0.8` set two lines earlier. A partial table must mean "these
/// fields", never "these fields, and defaults for everything else".
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WeightOverrides {
    #[serde(default)]
    pub authority: Option<f32>,
    #[serde(default)]
    pub rare_word: Option<f32>,
    #[serde(default)]
    pub markdown: Option<f32>,
    #[serde(default)]
    pub pdf: Option<f32>,
    #[serde(default)]
    pub web: Option<f32>,
    #[serde(default)]
    pub transcript: Option<f32>,
    #[serde(default)]
    pub memory: Option<f32>,
    #[serde(default)]
    pub current: Option<f32>,
    #[serde(default)]
    pub investigating: Option<f32>,
    #[serde(default)]
    pub proposed: Option<f32>,
    #[serde(default)]
    pub superseded: Option<f32>,
}

fn one() -> f32 {
    1.0
}

pub(crate) fn default_transcript_weight() -> f32 {
    // Swept against a small golden set over an index of a small vault and a
    // few hundred session transcripts. Unweighted recall was 0.71 at the thorough
    // tier; 0.75 gave 0.83; 0.45 and 0.30 both gave 0.86, and 0.94 at
    // exhaustive against a notes-only baseline of 0.97. 0.45 is chosen over
    // 0.30 because they measure the same and 0.45 keeps transcripts more
    // findable when they ARE the best answer.
    0.45
}

pub(crate) fn default_weights() -> Weights {
    Weights {
        markdown: one(),
        pdf: one(),
        web: one(),
        transcript: default_transcript_weight(),
        memory: one(),
        authority: 0.0,
        rare_word: 0.0,
        current: one(),
        investigating: one(),
        proposed: one(),
        superseded: one(),
        decay: Decay::default(),
    }
}

#[cfg(test)]
mod tests {
    use crate::shared::domain::config::Config;

    /// The four lifecycle multipliers must ship INERT — 1.0 — down BOTH default
    /// paths, and the two paths are not the same code.
    ///
    /// `Config::default()` and `toml::from_str("")` both reach `default_weights()`,
    /// the hand-written literal, because `weights` itself carries
    /// `#[serde(default = "default_weights")]`. The FIELD-level
    /// `#[serde(default = "one")]` attributes only fire when a `[weights]` table is
    /// PRESENT and the field is absent — which is what a real user's config looks
    /// like the moment they set any one weight.
    ///
    /// Those two defaults live two dozen lines apart, one in a field attribute and
    /// one in a freestanding function, and nothing but this test makes them agree.
    /// Measured cost of them disagreeing: changing the attribute to a bare
    /// `#[serde(default)]` yields `0.0` for an `f32`, so a user who set only
    /// `transcript` would silently get `superseded = 0.0` — every superseded record
    /// crushed to zero relevance rather than left alone — with the whole suite green.
    #[test]
    fn a_partial_weights_table_still_ships_every_lifecycle_multiplier_inert() {
        use crate::shared::domain::lifecycle::Lifecycle;

        // A `[weights]` table that names ONE key. This is the path the literal
        // never covers.
        let partial: Config = toml::from_str("[weights]\ntranscript = 0.5\n").unwrap();
        assert_eq!(partial.weights.transcript, 0.5, "the key the user set");

        for (label, w) in [
            ("partial [weights] table", &partial.weights),
            ("hand-written literal", &Config::default().weights),
        ] {
            assert_eq!(
                w.lifecycle_weight(Lifecycle::Superseded),
                1.0,
                "{label}: superseded ships at 1.0 because every surface labels a \
                 superseded hit with its replacement; see `Weights::superseded`"
            );
            assert_eq!(
                w.lifecycle_weight(Lifecycle::Current),
                1.0,
                "{label}: current"
            );
            assert_eq!(
                w.lifecycle_weight(Lifecycle::Proposed),
                1.0,
                "{label}: proposed — most notes carry no `status:` at all and land here"
            );
            assert_eq!(
                w.lifecycle_weight(Lifecycle::Investigating),
                1.0,
                "{label}: investigating"
            );
        }
    }
}
