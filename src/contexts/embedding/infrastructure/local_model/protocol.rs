use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Query,
    Doc,
    Stats,
    Exit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub v: u32,
    pub kind: Kind,
    #[serde(default)]
    pub texts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stats {
    pub pid: u32,
    pub rss_bytes: u64,
    pub idle_secs: u64,
    pub served: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub v: u32,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vectors: Option<Vec<Vec<f32>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<Stats>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Response {
    pub fn vectors(model: &str, vectors: Vec<Vec<f32>>) -> Response {
        Response {
            v: PROTOCOL_VERSION,
            model: model.to_string(),
            vectors: Some(vectors),
            stats: None,
            error: None,
        }
    }

    pub fn stats(model: &str, stats: Stats) -> Response {
        Response {
            v: PROTOCOL_VERSION,
            model: model.to_string(),
            vectors: None,
            stats: Some(stats),
            error: None,
        }
    }

    pub fn failure(model: &str, message: impl Into<String>) -> Response {
        Response {
            v: PROTOCOL_VERSION,
            model: model.to_string(),
            vectors: None,
            stats: None,
            error: Some(message.into()),
        }
    }
}
