use crate::contexts::agents::files::Unparseable;
use crate::contexts::agents::{
    self, Agent, AgentEnv, AgentError, AgentId, AgentMetadata, Change, ConnectOptions, Detected,
    Status,
};
use crate::shared::domain::agent_refusal::AgentRefusal;
use crate::shared::domain::dashboard_error::DashboardError;
use serde_json::{json, Value};

pub const PROBE_PANICKED: &str =
    "rhebok could not check this agent: its probe panicked. Run `rhebok agents` to see the error";

fn row(
    metadata: &AgentMetadata,
    detected: &Detected,
    status: &Status,
    snippet: Option<String>,
) -> Value {
    let mut v = json!({
        "id": metadata.id.as_str(),
        "name": metadata.name,
        "gives": metadata.gives,
        "homepage": metadata.homepage,
        "recommended": metadata.recommended,
        "detected": detected,
        "status": { "state": status.state() },
        "capabilities": metadata.capabilities,
        "snippet": snippet,
    });
    if let Some(reason) = status.reason() {
        v["status"]["reason"] = json!(reason);
    }
    v
}

pub fn agent_json(agent: &dyn Agent, env: &AgentEnv) -> Value {
    let mut v = row(
        agent.metadata(),
        &agent.detect(env),
        &agent.status(env),
        agent.snippet(env),
    );
    if let Some(on) = agent.instructions(env) {
        v["instructions"] = json!(on);
    }
    v
}

fn probe_failed_json(metadata: &AgentMetadata) -> Value {
    let undetected = Detected {
        installed: false,
        version: None,
        config_path: None,
    };
    row(
        metadata,
        &undetected,
        &Status::Broken(PROBE_PANICKED.to_string()),
        None,
    )
}

pub fn snippets(env: &AgentEnv) -> Value {
    json!({
        "mcp_json": agents::mcp_json_snippet(env),
        "codex_toml": agents::codex_toml_snippet(env),
    })
}

pub fn list(env: &AgentEnv) -> Value {
    json!({ "agents": rows(&agents::all(), env), "snippets": snippets(env) })
}

fn rows(agents: &[Box<dyn Agent>], env: &AgentEnv) -> Vec<Value> {
    std::thread::scope(|s| {
        let handles: Vec<_> = agents
            .iter()
            .map(|a| (a.metadata(), s.spawn(move || agent_json(a.as_ref(), env))))
            .collect();
        handles
            .into_iter()
            .map(|(metadata, h)| h.join().unwrap_or_else(|_| probe_failed_json(metadata)))
            .collect()
    })
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct AgentRequest {
    pub id: String,
    #[serde(default)]
    pub instructions: bool,
}

impl AgentRefusal {
    fn of(e: &anyhow::Error) -> Self {
        if e.downcast_ref::<Unparseable>().is_some() {
            return AgentRefusal::Unparseable;
        }
        match e.downcast_ref::<AgentError>() {
            Some(AgentError::Unknown(_)) => AgentRefusal::UnknownAgent,
            Some(AgentError::BadOption(_)) => AgentRefusal::BadOption,
            Some(AgentError::Unavailable(_)) => AgentRefusal::Unavailable,
            None => AgentRefusal::Failed,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AgentFailure {
    pub kind: AgentRefusal,
    pub message: String,
}

impl From<anyhow::Error> for AgentFailure {
    fn from(e: anyhow::Error) -> Self {
        AgentFailure {
            kind: AgentRefusal::of(&e),
            message: format!("{e:#}"),
        }
    }
}

impl From<AgentError> for AgentFailure {
    fn from(e: AgentError) -> Self {
        anyhow::Error::new(e).into()
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct AgentChanged {
    pub agent: Value,
    pub change: Change,
}

fn outcome(
    env: &AgentEnv,
    raw_id: &str,
    act: impl FnOnce(&dyn Agent) -> anyhow::Result<Change>,
) -> Result<AgentChanged, AgentFailure> {
    let id = AgentId::parse(raw_id).ok_or_else(|| AgentError::Unknown(raw_id.to_string()))?;
    let agent = agents::find(id);
    let change = act(agent.as_ref())?;
    Ok(AgentChanged {
        agent: agent_json(agent.as_ref(), env),
        change,
    })
}

pub(crate) fn connect_agent(
    env: &AgentEnv,
    req: &AgentRequest,
) -> Result<AgentChanged, AgentFailure> {
    let opts = ConnectOptions {
        instructions: req.instructions,
    };
    outcome(env, &req.id, |a| agents::connect(a, env, &opts))
}

pub(crate) fn disconnect_agent(
    env: &AgentEnv,
    req: &AgentRequest,
) -> Result<AgentChanged, AgentFailure> {
    outcome(env, &req.id, |a| a.disconnect(env))
}

static AGENT_WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) fn one_at_a_time(
    req: &AgentRequest,
    act: impl FnOnce(&AgentRequest) -> Result<AgentChanged, AgentFailure>,
) -> Result<AgentChanged, DashboardError> {
    if req.id.trim().is_empty() {
        return Err(DashboardError::BadRequest("no agent id given".to_string()));
    }
    let _writing = AGENT_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    act(req).map_err(|f| DashboardError::AgentRefused {
        kind: f.kind,
        message: f.message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::infrastructure::install_paths::Paths;

    struct PanickingProbe;

    impl Agent for PanickingProbe {
        fn metadata(&self) -> &'static AgentMetadata {
            crate::contexts::agents::find(AgentId::Codex).metadata()
        }
        fn detect(&self, _env: &AgentEnv) -> Detected {
            panic!("the probe failed on purpose")
        }
        fn status(&self, _env: &AgentEnv) -> Status {
            panic!("the probe failed on purpose")
        }
        fn connect(&self, _env: &AgentEnv, _opts: &ConnectOptions) -> anyhow::Result<Change> {
            unreachable!()
        }
        fn disconnect(&self, _env: &AgentEnv) -> anyhow::Result<Change> {
            unreachable!()
        }
        fn snippet(&self, _env: &AgentEnv) -> Option<String> {
            panic!("the probe failed on purpose")
        }
    }

    fn missing_keys(probed: &Value, failed: &Value, at: &str, out: &mut Vec<String>) {
        let (Some(probed), Some(failed)) = (probed.as_object(), failed.as_object()) else {
            return;
        };
        for (key, value) in probed {
            let path = format!("{at}/{key}");
            match failed.get(key) {
                Some(other) => missing_keys(value, other, &path, out),
                None => out.push(path),
            }
        }
    }

    #[test]
    fn a_panicked_probe_returns_every_field_a_probed_agent_has() {
        let t = tempfile::tempdir().unwrap();
        let paths = Paths::at(&t.path().join("rhebok"), vec![], t.path().join("cache"));
        let env = AgentEnv::at(t.path(), paths, vec![]);
        let agents: Vec<Box<dyn Agent>> = vec![
            crate::contexts::agents::find(AgentId::Codex),
            Box::new(PanickingProbe),
        ];

        let listed = rows(&agents, &env);

        let mut probed = listed[0].clone();
        probed.as_object_mut().unwrap().remove("instructions");
        let mut missing = Vec::new();
        missing_keys(&probed, &listed[1], "", &mut missing);
        assert!(missing.is_empty(), "missing {missing:?} in {}", listed[1]);
        assert_eq!(listed[1]["id"], "codex");
        assert_eq!(listed[1]["status"]["state"], "broken");
        assert_eq!(listed[1]["status"]["reason"], PROBE_PANICKED);
        assert_eq!(listed[1]["detected"]["installed"], false);
    }
}
