use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionAgent {
    ClaudeCode,
    Codex,
}

impl SessionAgent {
    pub const ALL: [SessionAgent; 2] = [SessionAgent::ClaudeCode, SessionAgent::Codex];

    pub fn id(self) -> &'static str {
        match self {
            SessionAgent::ClaudeCode => "claude-code",
            SessionAgent::Codex => "codex",
        }
    }

    pub fn scheme(self) -> &'static str {
        match self {
            SessionAgent::ClaudeCode => "claude-session://",
            SessionAgent::Codex => "codex-session://",
        }
    }

    pub fn from_uri(uri: &str) -> Option<SessionAgent> {
        Self::ALL.into_iter().find(|a| uri.starts_with(a.scheme()))
    }

    pub fn path_of(uri: &str) -> Option<&Path> {
        let agent = Self::from_uri(uri)?;
        uri.strip_prefix(agent.scheme()).map(Path::new)
    }

    pub fn uri_for(self, canonical: &Path) -> String {
        format!("{}{}", self.scheme(), canonical.display())
    }
}
