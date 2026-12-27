use crate::contexts::agents::infrastructure::api;
use crate::contexts::agents::AgentEnv;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(transparent)]
pub struct AgentList(pub serde_json::Value);

pub fn list_agents(env: &AgentEnv) -> AgentList {
    AgentList(api::list(env))
}
