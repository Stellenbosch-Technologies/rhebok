use super::reply::{output_schema, reply};
use super::RhebokTools;
use crate::contexts::memory;
use crate::contexts::retrieval::budget;
use crate::shared::domain::config::Config;
use anyhow::Result;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ErrorData};
use rmcp::{schemars, tool, tool_router};
use std::path::Path;

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
pub struct MemoriesArgs {
    /// Only memories of this kind: "lesson", "fact" or "episode". Omit for every kind.
    pub kind: Option<String>,
    /// "global" for the memories that apply in every project, or an absolute project path for the memories saved for that project. Omit for all of them.
    pub scope: Option<String>,
    /// How many to return, newest first: 1 to 200. The default is 50.
    pub limit: Option<usize>,
}

pub const DEFAULT_MEMORY_LIMIT: usize = 50;

pub const MAX_MEMORY_LIMIT: usize = 200;

#[derive(Debug, Clone, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct MemoryOutput {
    /// The id rhebok_delete_memory takes.
    pub id: String,
    /// "lesson", "fact" or "episode".
    pub kind: String,
    /// The memory's title.
    pub title: String,
    /// The memory's full text.
    pub text: String,
    /// "global", or the absolute path of the project it was saved for.
    pub scope: String,
    /// Who saved it: "user", "claude" or "distill" (distilled from a finished session).
    pub origin: String,
    /// 0 to 100.
    pub confidence: u8,
    /// When it was saved, in Unix seconds.
    pub created: i64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct MemoriesOutput {
    /// The matching memories, newest first, at most `limit` of them.
    pub memories: Vec<MemoryOutput>,
    /// How many memories matched before `limit` was applied.
    pub total: usize,
    /// Why nothing could be listed: the memory store is disabled or unreadable, or an argument was invalid. Null on every normal answer, an empty one included.
    pub error: Option<String>,
}

impl MemoriesOutput {
    fn failed(error: String) -> Self {
        Self {
            memories: Vec::new(),
            total: 0,
            error: Some(error),
        }
    }
}

pub fn memories_at(cfg: &Config, root: &Path, args: &MemoriesArgs) -> MemoriesOutput {
    if !cfg.memory.enabled {
        return MemoriesOutput::failed(memory::DISABLED.to_string());
    }
    let kind = match args
        .kind
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())
    {
        None => None,
        Some(k) => match memory::MemoryKind::parse(k) {
            Some(kind) => Some(kind),
            None => {
                return MemoriesOutput::failed(format!(
                    "kind must be lesson, fact or episode, got `{k}`"
                ))
            }
        },
    };
    let scope = args
        .scope
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let global_only = scope == Some("global");
    let filter = memory::Filter {
        kind,
        project: scope.filter(|_| !global_only).map(std::path::PathBuf::from),
    };
    let reader = memory::MemoryReader::at(root);
    let listed = match memory::ListMemoriesHandler::new(&reader).handle(&filter) {
        Ok(listed) => listed,
        Err(e) => return MemoriesOutput::failed(format!("{e:#}")),
    };
    let matching: Vec<memory::Memory> = listed
        .into_iter()
        .filter(|m| !global_only || m.facts.project.is_none())
        .collect();
    let limit = args
        .limit
        .unwrap_or(DEFAULT_MEMORY_LIMIT)
        .clamp(1, MAX_MEMORY_LIMIT);
    let safe = budget::escape_reserved_tags;
    MemoriesOutput {
        total: matching.len(),
        memories: matching
            .into_iter()
            .take(limit)
            .map(|m| MemoryOutput {
                id: m.id,
                kind: m.facts.kind.as_str().to_string(),
                title: safe(&m.title),
                text: safe(&m.text),
                scope: m.facts.project.unwrap_or_else(|| "global".to_string()),
                origin: m.facts.origin.as_str().to_string(),
                confidence: m.facts.confidence,
                created: m.facts.created,
            })
            .collect(),
        error: None,
    }
}

impl RhebokTools {
    pub fn memories(&self, args: &MemoriesArgs) -> MemoriesOutput {
        memories_at(&self.config, &memory::default_root(), args)
    }
}

#[tool_router(router = list_memories_tool, vis = "pub(super)")]
impl RhebokTools {
    #[tool(
        title = "List saved memories",
        annotations(
            title = "List saved memories",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        ),
        output_schema = output_schema::<MemoriesOutput>(),
        description = "List the memories rhebok has saved for the user (lessons, facts and \
                       episodes), newest first, with each one's id, scope, origin, confidence and \
                       full text.\n\nUse it when the user asks what you remember about them, to \
                       find the id rhebok_delete_memory takes, or to check whether a rule is \
                       already saved before rhebok_save_memory. It filters and does not rank: to \
                       find the memories about a topic, use rhebok_search_knowledge, which \
                       retrieves memories beside notes.\n\nParameters: combine `kind` and `scope` \
                       to narrow the list, for example kind \"lesson\" with scope \"global\" for \
                       the rules that apply everywhere. A project path as `scope` lists only that \
                       project's own memories, not the global ones. Raise `limit` up to 200 when \
                       `total` shows the list was cut.\n\nBehavior: it embeds nothing, so it \
                       works while the embedding server is down. It also lists the memories that \
                       the session-start lessons hold back for low confidence.\n\nReturns: \
                       `memories`, and `total`, which counts every match before `limit` is \
                       applied. `error` explains an empty answer that could not be given, for \
                       example when memory is disabled."
    )]
    async fn rhebok_list_memories(
        &self,
        Parameters(args): Parameters<MemoriesArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let tools = self.clone();
        let out = tokio::task::spawn_blocking(move || tools.memories(&args))
            .await
            .unwrap_or_else(|e| MemoriesOutput::failed(format!("worker panicked: {e}")));
        let text = serde_json::to_string(&out).unwrap_or_else(|_| "{}".to_string());
        Ok(reply(text, &out))
    }
}
