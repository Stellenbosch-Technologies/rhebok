use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EntitiesConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub link: bool,
    #[serde(default, rename = "match")]
    pub match_query: bool,
}

impl EntitiesConfig {
    pub fn follows_links(&self) -> bool {
        self.enabled && self.link
    }

    pub fn matches_query(&self) -> bool {
        self.enabled && self.match_query
    }
}
