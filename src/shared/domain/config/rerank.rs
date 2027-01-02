use crate::shared::domain::config::{Rerank, Surface};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScoreScale {
    #[default]
    Logit,
    Probability,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RerankConfig {
    pub url: String,
    pub start_server: bool,
    pub model: String,
    pub scale: ScoreScale,
    pub weight: f32,
    pub timeout_ms: u32,
    pub hook_threshold: f32,
    pub mcp_threshold: f32,
}

impl Default for RerankConfig {
    fn default() -> Self {
        RerankConfig {
            url: String::new(),
            start_server: false,
            model: "bge-reranker-v2-m3".to_string(),
            scale: ScoreScale::default(),
            weight: 0.17,
            timeout_ms: 1500,
            hook_threshold: 0.72,
            mcp_threshold: 0.7,
        }
    }
}

impl RerankConfig {
    pub fn is_on(&self) -> bool {
        !self.url.trim().is_empty()
    }

    pub fn threshold_for(&self, surface: Surface) -> f32 {
        match surface {
            Surface::Hook => self.hook_threshold,
            Surface::Mcp => self.mcp_threshold,
        }
    }

    pub fn stage_for(&self, tier_name: &str) -> Option<Rerank> {
        let candidates = match tier_name {
            _ if !self.is_on() => return None,
            "instant" => return None,
            "fast" | "balanced" => 20,
            _ => 50,
        };
        Some(Rerank {
            candidates,
            timeout_ms: self.timeout_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::shared::domain::config::{Config, Profile, Rerank, Surface};

    fn with_reranker(extra: &str) -> Config {
        toml::from_str(&format!(
            "[rerank]\nurl = \"http://127.0.0.1:8088\"\n{extra}"
        ))
        .unwrap()
    }

    #[test]
    fn reranking_ships_off() {
        let c = Config::default();
        assert!(!c.rerank.is_on());
        for tier in 0..=4 {
            assert_eq!(c.tier(tier), Profile::tier(tier), "tier {tier}");
        }
    }

    #[test]
    fn a_url_turns_reranking_on_for_every_tier_but_instant() {
        let c = with_reranker("timeout_ms = 900\n");
        let candidates: Vec<Option<usize>> = (0..=4)
            .map(|t| c.tier(t).rerank.map(|r| r.candidates))
            .collect();
        assert_eq!(candidates, [None, Some(20), Some(20), Some(50), Some(50)]);
        assert_eq!(c.tier(0), Profile::tier(0));
    }

    #[test]
    fn a_reranked_tier_gets_the_reranker_s_time_on_top_of_its_own() {
        let c = with_reranker("timeout_ms = 900\n");
        assert_eq!(c.tier(1).budget_ms, Profile::tier(1).budget_ms + 900);
        assert_eq!(
            c.tier(1).rerank,
            Some(Rerank {
                candidates: 20,
                timeout_ms: 900
            })
        );
    }

    #[test]
    fn an_unlimited_budget_stays_unlimited_with_a_reranker() {
        let c = with_reranker("\n[budget_ms]\nfast = 0\n");
        assert_eq!(c.tier(1).budget_ms, 0);
    }

    #[test]
    fn each_surface_reads_its_own_reranked_threshold() {
        let c = with_reranker("hook_threshold = 0.9\nmcp_threshold = 0.4\n");
        assert_eq!(c.rerank.threshold_for(Surface::Hook), 0.9);
        assert_eq!(c.rerank.threshold_for(Surface::Mcp), 0.4);
    }
}
