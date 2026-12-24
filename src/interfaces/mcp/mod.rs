mod delete_memory;
mod failures;
mod get_context;
mod get_status;
mod hits;
mod list_memories;
mod list_related;
mod opened_packs;
mod read_document;
mod reply;
mod save_memory;
mod search_knowledge;
mod update_index;

pub use crate::contexts::retrieval::find_sections::ReadablePacks;
pub use delete_memory::{ForgetArgs, ForgetOutput};
pub use get_context::ContextArgs;
pub use get_status::{
    status_at, SkippedOutput, StatusArgs, StatusOutput, DEFAULT_STATUS_SKIPPED, MAX_STATUS_SKIPPED,
};
pub use hits::{ConnectedOutput, HitOutput, HitsOutput, SuccessorOutput};
pub use list_memories::{
    memories_at, MemoriesArgs, MemoriesOutput, MemoryOutput, DEFAULT_MEMORY_LIMIT, MAX_MEMORY_LIMIT,
};
pub use list_related::RelatedArgs;
pub use read_document::{
    read_document, DocumentOutput, ReadArgs, SectionOutput, DEFAULT_READ_LIMIT, MAX_READ_LIMIT,
};
pub use save_memory::{
    resolve_remember, RememberArgs, RememberOutput, RememberStatus, ReplacedMemory,
};
pub use search_knowledge::SearchArgs;
pub use update_index::{
    run_index_mode, run_index_mode_given, IndexArgs, IndexMode, IndexOutput, BACKFILL_BUDGET,
};

use crate::shared::domain::config::Config;
use anyhow::Result;
use opened_packs::SearchCache;
use rmcp::handler::server::tool::ToolRouter;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, ErrorData, Implementation, ServerCapabilities,
    ServerConfig,
};
use rmcp::{tool_handler, ServerHandler, ServiceExt};
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};

pub const RENAMED_TOOLS: &[(&str, &str)] = &[
    ("rhebok_search", "rhebok_search_knowledge"),
    ("rhebok_context", "rhebok_get_context"),
    ("rhebok_related", "rhebok_list_related"),
    ("rhebok_index", "rhebok_update_index"),
    ("rhebok_remember", "rhebok_save_memory"),
    ("rhebok_memories", "rhebok_list_memories"),
    ("rhebok_forget", "rhebok_delete_memory"),
];

pub fn current_tool_name(name: &str) -> &str {
    RENAMED_TOOLS
        .iter()
        .find(|(old, _)| *old == name)
        .map_or(name, |(_, new)| new)
}

#[derive(Clone)]
pub struct RhebokTools {
    config: Config,
    cache: Arc<Mutex<SearchCache>>,
    pack_opens: Arc<AtomicUsize>,
    tool_router: ToolRouter<Self>,
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for RhebokTools {
    async fn call_tool(
        &self,
        mut request: CallToolRequestParams,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let name = current_tool_name(&request.name).to_string();
        request.name = name.into();
        let call = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        self.tool_router.call(call).await
    }

    fn get_info(&self) -> ServerConfig {
        // ServerConfig (= InitializeResult) is #[non_exhaustive]: a struct literal
        // will not compile. Build with `new`, then set the optional fields.
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(
                Implementation::new("rhebok", env!("CARGO_PKG_VERSION"))
                    .with_website_url("https://github.com/Stellenbosch-Technologies/rhebok"),
            );
        info.instructions = Some(
            "Search and read the user's personal knowledge base, plus durable memory. \
             rhebok_get_context gets what belongs with the user's message; \
             rhebok_search_knowledge runs a query you write; rhebok_read_document reads a \
             hit's whole document; rhebok_list_related follows its links; rhebok_get_status \
             says what is indexed and rhebok_update_index updates it. rhebok_save_memory saves \
             lessons, facts and episodes; rhebok_list_memories lists them; \
             rhebok_delete_memory deletes one."
                .into(),
        );
        info
    }
}

pub fn serve(config: Config) -> Result<()> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let service = RhebokTools::new(config)
                .serve(rmcp::transport::stdio())
                .await?;
            service.waiting().await?;
            Ok::<_, anyhow::Error>(())
        })
}

impl RhebokTools {
    pub fn tool_description(name: &str) -> Option<String> {
        Self::every_tool()
            .list_all()
            .into_iter()
            .find(|t| t.name == name)
            .and_then(|t| t.description.map(|d| d.to_string()))
    }

    pub fn tools() -> Vec<String> {
        Self::every_tool()
            .list_all()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect()
    }

    pub fn new(config: Config) -> Self {
        Self {
            config,
            cache: Arc::default(),
            pack_opens: Arc::default(),
            tool_router: Self::every_tool(),
        }
    }

    fn every_tool() -> ToolRouter<Self> {
        Self::search_knowledge_tool()
            + Self::get_context_tool()
            + Self::list_related_tool()
            + Self::save_memory_tool()
            + Self::delete_memory_tool()
            + Self::list_memories_tool()
            + Self::read_document_tool()
            + Self::update_index_tool()
            + Self::get_status_tool()
    }
}
