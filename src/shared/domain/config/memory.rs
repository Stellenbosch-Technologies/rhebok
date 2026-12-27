use crate::shared::domain::config::default_true;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_lessons_max_tokens")]
    pub lessons_max_tokens: usize,
    #[serde(default = "default_min_confidence")]
    pub min_confidence: u8,
    #[serde(default = "default_duplicate_similarity")]
    pub duplicate_similarity: f32,
    #[serde(default = "default_episode_half_life_days")]
    pub episode_half_life_days: f32,
    #[serde(default = "default_episode_decay_floor")]
    pub episode_decay_floor: f32,
    #[serde(default = "default_true")]
    pub distill_episodes: bool,
    #[serde(default = "default_distill_after_hours")]
    pub distill_after_hours: f32,
    #[serde(default = "default_distill_idle_secs")]
    pub distill_idle_secs: u64,
    #[serde(default = "default_distill_model")]
    pub distill_model: String,
    #[serde(default = "default_max_memories")]
    pub max_memories: usize,
}

fn default_lessons_max_tokens() -> usize {
    600
}

fn default_min_confidence() -> u8 {
    80
}

fn default_duplicate_similarity() -> f32 {
    0.94
}

fn default_episode_half_life_days() -> f32 {
    30.0
}

fn default_episode_decay_floor() -> f32 {
    0.85
}

fn default_distill_after_hours() -> f32 {
    3.0
}

fn default_distill_idle_secs() -> u64 {
    60
}

fn default_distill_model() -> String {
    "qwen3:4b-instruct".into()
}

fn default_max_memories() -> usize {
    10_000
}

impl Default for MemoryConfig {
    fn default() -> Self {
        MemoryConfig {
            enabled: true,
            lessons_max_tokens: default_lessons_max_tokens(),
            min_confidence: default_min_confidence(),
            duplicate_similarity: default_duplicate_similarity(),
            episode_half_life_days: default_episode_half_life_days(),
            episode_decay_floor: default_episode_decay_floor(),
            distill_episodes: true,
            distill_after_hours: default_distill_after_hours(),
            distill_idle_secs: default_distill_idle_secs(),
            distill_model: default_distill_model(),
            max_memories: default_max_memories(),
        }
    }
}

impl MemoryConfig {
    pub fn episode_decay(&self, age_days: f32) -> f32 {
        let floor = self.episode_decay_floor.clamp(0.0, 1.0);
        if self.episode_half_life_days <= 0.0 || age_days <= 0.0 {
            return 1.0;
        }
        floor + (1.0 - floor) * 0.5f32.powf(age_days / self.episode_half_life_days)
    }
}
