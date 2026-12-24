use super::reply::{output_schema, reply};
use super::RhebokTools;
use crate::contexts::corpus;
use crate::shared::domain::config::Config;
use crate::shared::infrastructure::{own_binary, pack};
use anyhow::Result;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ErrorData};
use rmcp::{schemars, tool, tool_router};

#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    serde::Deserialize,
    serde::Serialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum IndexMode {
    #[default]
    Changes,
    Backfill,
    Compact,
}

impl IndexMode {
    pub fn as_str(self) -> &'static str {
        match self {
            IndexMode::Changes => "changes",
            IndexMode::Backfill => "backfill",
            IndexMode::Compact => "compact",
        }
    }
}

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
pub struct IndexArgs {
    /// "changes" (the default) reads new and changed files. "backfill" embeds the sections still waiting for an embedding. "compact" rebuilds the index from its own stored rows without embedding anything.
    pub mode: Option<IndexMode>,
}

pub const BACKFILL_BUDGET: std::time::Duration = std::time::Duration::from_secs(120);

#[derive(Debug, Clone, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct IndexOutput {
    /// The mode that ran: "changes", "backfill" or "compact".
    pub mode: IndexMode,
    /// True when the run finished and its index is now live.
    pub ok: bool,
    /// Documents read for the first time.
    pub added: usize,
    /// Documents re-read because their file changed.
    pub updated: usize,
    /// Documents removed because their file is gone.
    pub deleted: usize,
    /// For "changes", the sections of the documents this run read, so 0 when nothing changed; for "compact", every section in the index. Null for "backfill".
    pub chunks: Option<usize>,
    /// Sections embedded by a "backfill" run. 0 for the other modes.
    pub embedded: usize,
    /// Sections still waiting for an embedding after a "backfill" run; call it again while this is above 0. Null for the other modes.
    pub vectors_pending: Option<usize>,
    /// Why the run failed or was refused. Null when `ok` is true.
    pub error: Option<String>,
}

impl IndexOutput {
    pub fn from_run(mode: IndexMode, run: Result<corpus::IndexStats>) -> Self {
        match run {
            Ok(s) => Self {
                mode,
                ok: true,
                added: s.added,
                updated: s.updated,
                deleted: s.deleted,
                chunks: Some(s.chunks),
                embedded: 0,
                vectors_pending: None,
                error: None,
            },
            Err(e) => Self::failed(mode, format!("{e:#}")),
        }
    }

    pub fn from_backfill(run: Result<corpus::BackfillStats>) -> Self {
        match run {
            Ok(s) => Self {
                mode: IndexMode::Backfill,
                ok: true,
                added: 0,
                updated: 0,
                deleted: 0,
                chunks: None,
                embedded: s.embedded,
                vectors_pending: Some(s.remaining),
                error: None,
            },
            Err(e) => Self::failed(IndexMode::Backfill, format!("{e:#}")),
        }
    }

    pub fn failed(mode: IndexMode, error: String) -> Self {
        Self {
            mode,
            ok: false,
            added: 0,
            updated: 0,
            deleted: 0,
            chunks: None,
            embedded: 0,
            vectors_pending: None,
            error: Some(error),
        }
    }

    pub fn describe(&self) -> String {
        match (&self.error, self.vectors_pending) {
            (Some(e), _) => format!("index failed: {e}"),
            (None, Some(pending)) => format!(
                "backfilled: {} sections embedded, {pending} still waiting",
                self.embedded
            ),
            (None, None) => format!(
                "indexed ({}): {} added, {} updated, {} deleted, {} chunks",
                self.mode.as_str(),
                self.added,
                self.updated,
                self.deleted,
                self.chunks.unwrap_or_default()
            ),
        }
    }
}

pub fn run_index_mode(cfg: &Config, mode: IndexMode) -> IndexOutput {
    run_index_mode_given(cfg, mode, own_binary::was_replaced())
}

pub fn run_index_mode_given(
    cfg: &Config,
    mode: IndexMode,
    binary_was_replaced: bool,
) -> IndexOutput {
    if binary_was_replaced {
        return IndexOutput::failed(
            mode,
            format!(
                "the rhebok binary was replaced while this server was running, and an index \
                 this older server wrote could be one the installed rhebok refuses. Nothing \
                 was indexed. Restart this server, then update the index again: {}",
                pack::manifest::RESTART
            ),
        );
    }
    match mode {
        IndexMode::Changes => IndexOutput::from_run(mode, corpus::index_now(cfg)),
        IndexMode::Compact => {
            IndexOutput::from_run(mode, corpus::run_index(cfg, corpus::IndexRun::compacting()))
        }
        IndexMode::Backfill => {
            IndexOutput::from_backfill(corpus::backfill_vectors(cfg, BACKFILL_BUDGET))
        }
    }
}

#[tool_router(router = update_index_tool, vis = "pub(super)")]
impl RhebokTools {
    #[tool(
        title = "Update the knowledge base index",
        annotations(
            title = "Update the knowledge base index",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        ),
        output_schema = output_schema::<IndexOutput>(),
        description = "Update the user's knowledge base index: read new and changed files, embed \
                       sections that are still waiting, or compact the index.\n\nUse it when the \
                       user has just added or edited files that a search does not find, when \
                       rhebok_get_status shows `vectors_pending` above 0, or when a search error \
                       asks for a compaction. Do not call it routinely: rhebok already indexes at \
                       the start of every session. Check rhebok_get_status first to see whether a \
                       run is already going.\n\nParameters: `mode` \"changes\" (the default) \
                       stats every configured source, reads only files whose size or modification \
                       time changed, and removes documents whose file is gone. \"backfill\" \
                       embeds waiting sections and starts no new batch after two minutes, though \
                       the batch under way and the final rebuild of the index can run past that; \
                       call it again while `vectors_pending` stays above 0. \"compact\" rebuilds \
                       the index from its own stored rows, which repairs a search that refuses \
                       its index and reclaims disk space, without reading any file or embedding \
                       anything.\n\nBehavior: \"changes\" and \"backfill\" send new text to the \
                       configured embedding server, which can take minutes for many files. Search \
                       answers from the previous index until the new one is swapped in. While \
                       another index run holds the lock, it refuses and changes \
                       nothing.\n\nReturns: the documents added, updated and deleted and the \
                       sections read, or for a backfill the sections embedded and still waiting; \
                       `error` says why a run failed or was refused."
    )]
    async fn rhebok_update_index(
        &self,
        Parameters(args): Parameters<IndexArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        // See rhebok_search_knowledge: blocking store/HTTP calls must run off the async
        // worker threads.
        let config = self.config.clone();
        let mode = args.mode.unwrap_or_default();
        let out = tokio::task::spawn_blocking(move || run_index_mode(&config, mode))
            .await
            .unwrap_or_else(|e| IndexOutput::failed(mode, format!("task panicked: {e}")));
        Ok(reply(out.describe(), &out))
    }
}
