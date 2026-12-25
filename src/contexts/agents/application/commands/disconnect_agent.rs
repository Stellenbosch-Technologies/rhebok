use crate::contexts::agents::infrastructure::api::{self, AgentChanged, AgentRequest};
use crate::contexts::agents::AgentEnv;
use crate::shared::domain::dashboard_error::DashboardError;

pub fn disconnect_agent(env: &AgentEnv, req: AgentRequest) -> Result<AgentChanged, DashboardError> {
    api::one_at_a_time(&req, |req| api::disconnect_agent(env, req))
}
