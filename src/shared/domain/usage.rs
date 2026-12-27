use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Usage {
    pub first_seen: i64,
    pub last_used: Option<i64>,
}

pub type Map = HashMap<String, Usage>;
