use super::reply::{output_schema, reply};
use super::RhebokTools;
use crate::contexts::memory;
use anyhow::Result;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ErrorData};
use rmcp::{schemars, tool, tool_router};

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct ForgetArgs {
    /// The memory's id, as shown in <rhebok-lessons>, in a (memory: …) line, or in rhebok_save_memory's reply. A unique prefix is enough; a prefix that matches two memories is refused.
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct ForgetOutput {
    /// True when a memory was deleted.
    pub forgotten: bool,
    /// The full id of the deleted memory.
    pub id: Option<String>,
    /// The deleted memory's kind.
    pub kind: Option<String>,
    /// The deleted memory's title.
    pub title: Option<String>,
    /// Why nothing was deleted: no memory has that id, the prefix matches more than one, or the memory store is disabled or busy.
    pub reason: Option<String>,
}

impl ForgetOutput {
    pub fn from_result(result: Result<memory::Memory>) -> Self {
        match result {
            Ok(m) => Self {
                forgotten: true,
                id: Some(m.id),
                kind: Some(m.facts.kind.as_str().to_string()),
                title: Some(m.title),
                reason: None,
            },
            Err(e) => Self::refused(format!("{e:#}")),
        }
    }

    pub fn refused(reason: String) -> Self {
        Self {
            forgotten: false,
            id: None,
            kind: None,
            title: None,
            reason: Some(reason),
        }
    }

    pub fn describe(&self) -> String {
        match (&self.id, &self.kind, &self.title, &self.reason) {
            (Some(id), Some(kind), Some(title), None) => format!("Forgot {kind} {id}: {title}"),
            (_, _, _, reason) => format!("Nothing forgotten: {}", reason.as_deref().unwrap_or("")),
        }
    }
}

#[tool_router(router = delete_memory_tool, vis = "pub(super)")]
impl RhebokTools {
    #[tool(
        title = "Delete a memory",
        annotations(
            title = "Delete a memory",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        ),
        output_schema = output_schema::<ForgetOutput>(),
        description = "Delete one saved memory (a lesson, fact or episode) by its id.\n\nUse it \
                       when the user says a memory is wrong or no longer applies. To correct a \
                       memory instead, save the new wording with rhebok_save_memory, which \
                       replaces the near-duplicate. To find an id, use \
                       rhebok_list_memories.\n\nParameters: `id` is usually 12 hex characters, \
                       such as c6f771fc1a36; an episode distilled from a session has that \
                       session's id instead. A shorter prefix works when exactly one memory \
                       starts with it, so c6f7 can be enough; a prefix that matches two memories \
                       deletes nothing.\n\nBehavior: there is no undo. The memory leaves \
                       session-start lessons and prompt retrieval at once, and restoring it means \
                       saving it again. It touches only rhebok's memory store, never the user's \
                       notes or files, so it cannot remove a search hit.\n\nReturns: `forgotten` \
                       with the deleted memory's id, kind and title. An id that matches nothing \
                       deletes nothing and says so in `reason`."
    )]
    async fn rhebok_delete_memory(
        &self,
        Parameters(args): Parameters<ForgetArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let config = self.config.clone();
        let out = tokio::task::spawn_blocking(move || {
            use crate::contexts::memory::{ForgetMemory, ForgetMemoryHandler, MemoryRepository};
            let repository = MemoryRepository::at_default_root();
            ForgetOutput::from_result(
                ForgetMemoryHandler::new(&repository, &config).handle(ForgetMemory { id: args.id }),
            )
        })
        .await
        .unwrap_or_else(|e| ForgetOutput::refused(format!("worker panicked: {e}")));
        Ok(reply(out.describe(), &out))
    }
}
