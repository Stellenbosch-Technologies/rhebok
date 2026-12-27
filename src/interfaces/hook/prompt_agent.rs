/// Entry point for both hooks. Returns `()` and swallows every error: the
/// UserPromptSubmit hook must never be able to block the user's prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptAgent {
    ClaudeCode,
    Codex,
    Gemini,
}

impl PromptAgent {
    pub fn parse(id: &str) -> Option<PromptAgent> {
        match id {
            "claude-code" => Some(PromptAgent::ClaudeCode),
            "codex" => Some(PromptAgent::Codex),
            "gemini" => Some(PromptAgent::Gemini),
            _ => None,
        }
    }

    pub fn prompt_of(self, input: &str) -> Option<String> {
        serde_json::from_str::<serde_json::Value>(input)
            .ok()
            .map(|v| v["prompt"].as_str().unwrap_or_default().to_string())
    }

    pub fn envelope(self, context: Option<&str>) -> Option<String> {
        match (self, context) {
            (PromptAgent::ClaudeCode | PromptAgent::Codex, Some(ctx)) => Some(
                serde_json::json!({
                    "hookSpecificOutput": {
                        "hookEventName": "UserPromptSubmit",
                        "additionalContext": ctx,
                    }
                })
                .to_string(),
            ),
            (PromptAgent::ClaudeCode | PromptAgent::Codex, None) => None,
            (PromptAgent::Gemini, Some(ctx)) => Some(
                serde_json::json!({ "hookSpecificOutput": { "additionalContext": ctx } })
                    .to_string(),
            ),
            (PromptAgent::Gemini, None) => Some("{}".to_string()),
        }
    }
}
