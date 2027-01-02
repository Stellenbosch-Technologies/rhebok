mod backup;
mod embed;
mod entities;
mod home_path;
mod memory;
mod pdf;
mod profile;
mod rerank;
mod surface;
mod update;
mod weights;

pub use backup::{BackupConfig, DriveConfig, S3Config};
pub use embed::{EmbedBackend, EmbedConfig, IndexBackend, KeepAlive};
pub use entities::EntitiesConfig;
pub(crate) use home_path::expand_tilde;
pub use memory::MemoryConfig;
pub use pdf::{ModelDownloads, OcrEngineChoice, OcrMode, PdfConfig};
pub use profile::{GraphExpansion, Profile, Rerank, Surface, TierBudgets};
pub use rerank::{RerankConfig, ScoreScale};
pub use surface::{SurfaceConfig, MCP_TRANSCRIPT_WEIGHT};
pub use update::UpdateConfig;
pub use weights::{Decay, WeightOverrides, Weights};

use crate::shared::domain::config::embed::default_embed;
use crate::shared::domain::config::surface::{
    default_hook, default_mcp, shipped_surface_overrides,
};
use crate::shared::domain::config::weights::{default_transcript_weight, default_weights};
use crate::shared::domain::{prehook_config, project_rules};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub(crate) fn default_true() -> bool {
    true
}

fn default_ignore() -> Vec<String> {
    vec!["_templates".to_string()]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Index past Claude Code sessions from `~/.claude/projects`.
    ///
    /// On by default because session history is one of the four sources this
    /// tool exists to search. But it is not listed in `sources`, so without a
    /// flag the user has no way to decline it — and it is easily the largest
    /// source, often hundreds of files and tens of MB on a machine used daily.
    #[serde(default = "default_true")]
    pub index_transcripts: bool,
    #[serde(default)]
    pub index_transcripts_max_age_days: Option<u32>,
    #[serde(default = "default_true")]
    pub index_codex_sessions: bool,
    /// Path components never indexed, matched exactly against every component.
    ///
    /// Defaults to Obsidian's template folder. Those files are placeholder
    /// skeletons whose text retrieves — measured at 0.802 on the live index
    /// against a 0.66 hook gate — and injecting an empty ADR template into a
    /// prompt is worse than injecting nothing.
    ///
    /// A LIST rather than a hardcoded skip, for two reasons: a user who keeps
    /// real notes under that name can empty it, and the exclusion appears in
    /// the config file where it can be found. Only `_templates` is defaulted,
    /// not `templates`/`Templates` — a broader default would silently drop
    /// content in vaults that use those names for notes, and widening it is one
    /// edit.
    #[serde(default = "default_ignore")]
    pub ignore: Vec<String>,
    #[serde(default = "default_hook")]
    pub hook: SurfaceConfig,
    #[serde(default = "default_mcp")]
    pub mcp: SurfaceConfig,
    #[serde(default = "default_embed")]
    pub embed: EmbedConfig,
    #[serde(default)]
    pub sources: Vec<PathBuf>,
    #[serde(default = "default_weights")]
    pub weights: Weights,
    #[serde(default)]
    pub pdf: PdfConfig,
    #[serde(default)]
    pub memory: MemoryConfig,
    #[serde(default)]
    pub entities: EntitiesConfig,
    #[serde(default)]
    pub update: UpdateConfig,
    #[serde(default)]
    pub budget_ms: TierBudgets,
    #[serde(default)]
    pub rerank: RerankConfig,
    #[serde(default)]
    pub backup: BackupConfig,
    #[serde(default)]
    pub prehook: prehook_config::PrehookConfig,
    #[serde(default)]
    pub projects: std::collections::BTreeMap<String, project_rules::ProjectConfig>,
    #[serde(default)]
    pub mounts: std::collections::BTreeMap<String, project_rules::MountConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            index_transcripts: true,
            index_transcripts_max_age_days: None,
            index_codex_sessions: true,
            ignore: default_ignore(),
            hook: default_hook(),
            mcp: default_mcp(),
            embed: default_embed(),
            sources: Vec::new(),
            weights: default_weights(),
            pdf: PdfConfig::default(),
            memory: MemoryConfig::default(),
            entities: EntitiesConfig::default(),
            update: UpdateConfig::default(),
            budget_ms: TierBudgets::default(),
            rerank: RerankConfig::default(),
            backup: BackupConfig::default(),
            prehook: prehook_config::PrehookConfig::default(),
            projects: std::collections::BTreeMap::new(),
            mounts: std::collections::BTreeMap::new(),
        }
    }
}

impl Config {
    /// Expand a leading `~` against the user's home directory.
    ///
    /// Only a leading `~` or `~/...`; a path like `foo/~/bar` is left alone,
    /// and so is `~user`, which we cannot resolve.
    pub fn expand_tilde_path(p: &std::path::Path) -> PathBuf {
        expand_tilde(p)
    }

    pub fn surface(&self, s: Surface) -> &SurfaceConfig {
        match s {
            Surface::Hook => &self.hook,
            Surface::Mcp => &self.mcp,
        }
    }

    /// The single source of the asymmetric defaults: hook is `fast`, the MCP tool
    /// is `thorough`. Applies whether the surface's table is absent or partial.
    pub fn quality_for(&self, s: Surface) -> u8 {
        self.surface(s).quality.unwrap_or(match s {
            Surface::Hook => 1,
            Surface::Mcp => 3,
        })
    }

    pub fn profile_for(&self, s: Surface) -> Profile {
        self.tier(self.quality_for(s))
    }

    pub fn tier(&self, t: u8) -> Profile {
        let mut profile = Profile::tier(t);
        if let Some(budget) = self.budget_ms.for_tier(profile.name) {
            profile.budget_ms = budget;
        }
        self.with_reranking(profile)
    }

    pub fn with_reranking(&self, mut profile: Profile) -> Profile {
        profile.rerank = self.rerank.stage_for(profile.name);
        if let (Some(stage), true) = (&profile.rerank, profile.budget_ms != 0) {
            profile.budget_ms += stage.timeout_ms;
        }
        profile
    }

    pub fn global_transcript_weight_is_shipped(&self) -> bool {
        self.weights.transcript == default_transcript_weight()
    }

    /// The weights a surface retrieves with: the global `[weights]` table with
    /// that surface's `[hook.weights]`/`[mcp.weights]` entries layered on top.
    ///
    /// One number cannot do both jobs. `relevance` is EFFECTIVE relevance and
    /// drives the gate as well as the ordering, so at the global transcript
    /// weight of 0.45 a transcript needs a 1.56 cosine to clear the hook's 0.70
    /// gate and a 1.22 cosine to clear the MCP's 0.55 — both arithmetically
    /// impossible. Transcripts could therefore never be injected or returned by
    /// an explicit search however plainly they were the answer; only the ungated
    /// CLI reached them. Ordering wants 0.45 (swept on a small golden set:
    /// 0.86 recall against 0.83 at 0.75), injection wants something above 0.82,
    /// and those are different numbers. Splitting them per surface lets the hook
    /// keep the strict one — it fires unasked on every prompt — while the MCP
    /// tool, which Claude calls deliberately and can judge the answer to, may be
    /// configured to let a strong transcript through.
    pub fn weights_for(&self, s: Surface) -> Weights {
        let base = if self.global_transcript_weight_is_shipped() {
            self.weights.overridden_by(&shipped_surface_overrides(s))
        } else {
            self.weights.clone()
        };
        base.overridden_by(&self.surface(s).weights)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY_SURFACE: [Surface; 2] = [Surface::Hook, Surface::Mcp];

    #[test]
    fn rare_word_ships_off() {
        let c = Config::default();
        assert_eq!(c.weights.rare_word, 0.0);
        for s in EVERY_SURFACE {
            assert_eq!(c.weights_for(s).rare_word, 0.0);
        }
    }

    #[test]
    fn config_check_refuses_a_rare_word_outside_zero_to_one() {
        use crate::contexts::settings::check::check;
        let mentions = |text: &str, path: &str| check(text).iter().any(|e| e.path == path);
        for bad in ["1.5", "-0.1"] {
            assert!(mentions(
                &format!("[weights]\nrare_word = {bad}\n"),
                "weights.rare_word"
            ));
            assert!(mentions(
                &format!("[hook.weights]\nrare_word = {bad}\n"),
                "hook.weights.rare_word"
            ));
        }
        for good in ["0.0", "1.0"] {
            assert!(check(&format!("[weights]\nrare_word = {good}\n")).is_empty());
            assert!(check(&format!("[hook.weights]\nrare_word = {good}\n")).is_empty());
        }
    }

    #[test]
    fn explicit_embed_concurrency_overrides_the_core_derived_default() {
        let c: Config = toml::from_str("[embed]\nconcurrency = 7\n").unwrap();
        assert_eq!(c.embed.concurrency, 7);
    }

    #[test]
    fn a_zero_tier_budget_in_config_is_kept_as_zero() {
        let c: Config = toml::from_str("[budget_ms]\nexhaustive = 0\n").unwrap();
        assert_eq!(c.tier(4).budget_ms, 0);
    }

    #[test]
    fn the_hook_gate_sits_above_the_measured_irrelevant_floor() {
        // The bounds are measured, and the measurement has been redone once.
        //
        // The first was four hand-checked queries: unrelated content at
        // 0.565-0.669, correct matches at 0.727-0.864, so the gate had to sit
        // between them and the guard read `> 0.67`. That floor was an artifact
        // of n=4. `rhebok bench`'s trade-off curve, over 222 golden cases at 650
        // documents, puts the tier-1 answer floor at 0.623 and shows a gate at
        // 0.70 cutting 18% of answer cases.
        //
        // The lower bound is now 0.63, which is what the curve supports: the
        // non-leaked negative ceiling is 0.708 (one document), transcript noise
        // clusters at or below 0.686, and below ~0.62 the negative class opens
        // up fast — 11 of 26 cases at 0.60 against 2 at 0.64. The guard's job is
        // unchanged: stop the gate sinking into the noise, where the hook
        // injects on every prompt.
        let c = Config::default();
        assert!(
            c.hook.threshold > 0.63,
            "hook gate must clear the noise floor"
        );
        assert!(
            c.hook.threshold < 0.727,
            "hook gate must not reject genuine matches"
        );
        assert!(
            c.mcp.threshold < c.hook.threshold,
            "an explicit search should be more permissive than an unasked injection"
        );
    }

    #[test]
    fn transcripts_are_indexed_by_default_but_can_be_declined() {
        assert!(Config::default().index_transcripts);
        let off: Config = toml::from_str("index_transcripts = false").unwrap();
        assert!(!off.index_transcripts);
        // A config that says nothing about it must still opt in.
        let quiet: Config = toml::from_str("[hook]\nthreshold = 0.6\n").unwrap();
        assert!(quiet.index_transcripts);
    }

    #[test]
    fn codex_sessions_are_indexed_by_default_but_can_be_declined() {
        assert!(Config::default().index_codex_sessions);
        let off: Config = toml::from_str("index_codex_sessions = false").unwrap();
        assert!(!off.index_codex_sessions);
        assert!(off.index_transcripts);
        let quiet: Config = toml::from_str("[hook]\nthreshold = 0.6\n").unwrap();
        assert!(quiet.index_codex_sessions);
    }

    #[test]
    fn transcript_age_limit_defaults_to_unset_and_round_trips() {
        assert_eq!(Config::default().index_transcripts_max_age_days, None);
        let limited: Config = toml::from_str("index_transcripts_max_age_days = 30").unwrap();
        assert_eq!(limited.index_transcripts_max_age_days, Some(30));
        let quiet: Config = toml::from_str("[hook]\nthreshold = 0.6\n").unwrap();
        assert_eq!(quiet.index_transcripts_max_age_days, None);
    }

    #[test]
    fn entities_ship_off() {
        let empty: Config = toml::from_str("").unwrap();
        for c in [Config::default(), empty] {
            assert!(!c.entities.enabled);
            assert!(!c.entities.link);
            assert!(!c.entities.match_query);
        }
    }

    #[test]
    fn entities_parse_from_toml() {
        let c: Config =
            toml::from_str("[entities]\nenabled = true\nlink = true\nmatch = true\n").unwrap();
        assert!(c.entities.enabled);
        assert!(c.entities.link);
        assert!(c.entities.match_query);
    }

    #[test]
    fn config_check_flags_link_or_match_without_enabled() {
        use crate::contexts::settings::check::check;
        for key in ["link", "match"] {
            let text = format!("[entities]\nenabled = false\n{key} = true\n");
            let path = format!("entities.{key}");
            assert!(check(&text).iter().any(|e| e.path == path), "{key}");
            let on = format!("[entities]\nenabled = true\n{key} = true\n");
            assert!(!check(&on).iter().any(|e| e.path == path), "{key} enabled");
        }
    }

    #[test]
    fn the_default_query_path_never_loads_the_enrichment_model() {
        let empty: Config = toml::from_str("").unwrap();
        for c in [Config::default(), empty] {
            assert!(!c.embed.contextual);
            assert_eq!(
                c.embed.keep_alive,
                crate::shared::domain::config::KeepAlive::from("30m")
            );
        }
    }

    #[test]
    fn decay_is_flat_through_the_grace_period_then_falls_to_the_floor() {
        let mut w = Config::default().weights;
        w.decay.enabled = true;
        let now = 1_800_000_000i64;
        let days = |n: f32| Some(now - (n * 86_400.0) as i64);

        assert_eq!(w.decay_weight("transcript", days(0.0), now), 1.0);
        assert_eq!(w.decay_weight("transcript", days(89.0), now), 1.0);
        let at_six_months = w.decay_weight("transcript", days(180.0), now);
        assert!(
            at_six_months < 0.65 && at_six_months > 0.45,
            "six months in, a transcript should be clearly demoted but not gone: {at_six_months}"
        );
        let at_a_year = w.decay_weight("transcript", days(365.0), now);
        assert!(
            (at_a_year - 0.5f32.powf(2.75)).abs() < 1e-4,
            "a year is 275 days past grace, 2.75 half-lives: {at_a_year}"
        );
        assert_eq!(
            w.decay_weight("transcript", days(3650.0), now),
            w.decay.floor,
            "a decade on, the floor holds"
        );
        assert_eq!(
            w.decay_weight("markdown", days(3650.0), now),
            1.0,
            "a vault note is not less true for being old"
        );
        assert_eq!(
            w.decay_weight("transcript", None, now),
            1.0,
            "never retrieved keeps full weight"
        );
        let mut off = w.clone();
        off.decay.enabled = false;
        assert_eq!(off.decay_weight("transcript", days(3650.0), now), 1.0);
    }
}
