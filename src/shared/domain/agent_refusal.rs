#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentRefusal {
    UnknownAgent,
    BadOption,
    Unavailable,
    Unparseable,
    Failed,
}
