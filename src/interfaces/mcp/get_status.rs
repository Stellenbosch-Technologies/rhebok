use super::reply::{output_schema, reply};
use super::RhebokTools;
use crate::contexts::memory;
use crate::contexts::settings::{check, edit};
use crate::shared::domain::config::Config;
use crate::shared::domain::skip;
use crate::shared::infrastructure::index_lock::an_index_run_is_in_progress;
use crate::shared::infrastructure::pack;
use crate::shared::infrastructure::store::{self, IndexReader};
use anyhow::Result;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ErrorData};
use rmcp::{schemars, tool, tool_router};
use std::path::Path;

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
pub struct StatusArgs {
    /// How many skipped files to list: 0 to 200. The default is 20.
    pub skipped_limit: Option<usize>,
}

pub const DEFAULT_STATUS_SKIPPED: usize = 20;

pub const MAX_STATUS_SKIPPED: usize = 200;

#[derive(Debug, Clone, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct SkippedOutput {
    /// The file the index did not read.
    pub path: String,
    /// Why it was skipped.
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct StatusOutput {
    /// The version of rhebok that answered.
    pub version: String,
    /// Documents in the index.
    pub documents: i64,
    /// Sections in the index, across every document.
    pub chunks: i64,
    /// Sections not embedded yet. Keyword search finds them; search by meaning does not until they are embedded.
    pub vectors_pending: i64,
    /// The embedding model the index was built with. Null when nothing is indexed.
    pub model: Option<String>,
    /// When the index in use was published, in Unix seconds. Null when nothing is indexed yet.
    pub last_indexed: Option<i64>,
    /// True while an index run or a backfill is in progress. Search answers from the previous index until it finishes.
    pub indexing: bool,
    /// The folders and files the user configured as sources, as absolute paths.
    pub sources: Vec<String>,
    /// True when past agent sessions are indexed beside the sources.
    pub sessions: bool,
    /// Files the last index run could not read, with the reason: at most `skipped_limit` of them, 20 by default. Files the user chose to ignore are not listed.
    pub skipped: Vec<SkippedOutput>,
    /// How many files the last index run could not read, the ones not listed included.
    pub skipped_total: usize,
    /// Saved memories by kind ("lesson", "fact", "episode"). Empty when memory is disabled or nothing is saved.
    pub memories: std::collections::BTreeMap<String, usize>,
    /// Problems in the config file. The hook ignores a setting it cannot read, so each one is a setting that is not in effect.
    pub config_problems: Vec<String>,
    /// Why the index could not be read, and what to do. The counts read 0 when this is set. Null on every normal answer, an empty index included.
    pub error: Option<String>,
}

pub fn status_at(
    cfg: &Config,
    db: &Path,
    memory_root: &Path,
    config_path: &Path,
    args: &StatusArgs,
) -> StatusOutput {
    let (snapshot, error) = match IndexReader::open(db, cfg.embed.dimensions) {
        Ok(store) => (Some(store.status_snapshot()), None),
        Err(e) if e.downcast_ref::<store::NoIndex>().is_some() => (None, None),
        Err(e) => (None, Some(RhebokTools::why_search_failed(&e))),
    };
    let snapshot = snapshot.unwrap_or(store::StatusSnapshot {
        documents: 0,
        chunks: 0,
        model: None,
        skipped: Vec::new(),
        ocr_pending: Vec::new(),
        vectors_pending: 0,
    });
    let (skipped, _) = skip::split_ignored(snapshot.skipped, &cfg.ignore);
    let last_indexed = std::fs::metadata(db.join(pack::manifest::MANIFEST_FILE))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64);
    let memories = if cfg.memory.enabled {
        memory::CountMemoriesHandler::new(&memory::MemoryReader::at(memory_root))
            .handle()
            .unwrap_or_default()
            .into_iter()
            .map(|(kind, n)| (kind.as_str().to_string(), n))
            .collect()
    } else {
        Default::default()
    };
    let config_problems = edit::read_document(config_path)
        .ok()
        .flatten()
        .map(|text| check::check(&text))
        .unwrap_or_default()
        .iter()
        .map(ToString::to_string)
        .collect();
    StatusOutput {
        version: env!("CARGO_PKG_VERSION").to_string(),
        documents: snapshot.documents,
        chunks: snapshot.chunks,
        vectors_pending: snapshot.vectors_pending,
        model: snapshot.model,
        last_indexed,
        indexing: an_index_run_is_in_progress(db),
        sources: cfg
            .sources
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        sessions: cfg.index_transcripts,
        skipped_total: skipped.len(),
        skipped: skipped
            .into_iter()
            .take(
                args.skipped_limit
                    .unwrap_or(DEFAULT_STATUS_SKIPPED)
                    .min(MAX_STATUS_SKIPPED),
            )
            .map(|s| SkippedOutput {
                path: s.path,
                reason: s.detail,
            })
            .collect(),
        memories,
        config_problems,
        error,
    }
}

impl RhebokTools {
    pub fn status(&self, args: &StatusArgs) -> StatusOutput {
        status_at(
            &self.config,
            &Config::db_path(),
            &memory::default_root(),
            &Config::config_path(),
            args,
        )
    }
}

#[tool_router(router = get_status_tool, vis = "pub(super)")]
impl RhebokTools {
    #[tool(
        title = "Get the knowledge base status",
        annotations(
            title = "Get the knowledge base status",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        ),
        output_schema = output_schema::<StatusOutput>(),
        description = "Get the state of the user's rhebok knowledge base: document and section \
                       counts, sections waiting for an embedding, the embedding model, when the \
                       index was last published, whether an index run is in progress, the \
                       sources, the files the index could not read and why, saved memories by \
                       kind, and config problems.\n\nUse it when a search finds nothing you \
                       expected, to tell an empty, stale or still-building index from a real \
                       no-match; before rhebok_update_index, to see whether a run is already \
                       going; or when the user asks what rhebok holds. It lists no documents or \
                       memories: use rhebok_search_knowledge and rhebok_list_memories for \
                       those.\n\nParameters: `skipped_limit` caps the list of unreadable files at \
                       20 by default. Raise it, up to 200, when `skipped_total` is larger and you \
                       need every file, for example to explain why a folder is missing; set it to \
                       0 when only the counts matter.\n\nBehavior: it reads only local files and \
                       makes no network call, so it cannot tell whether the embedding server is \
                       up; a failing search reports that. During an index run it answers from the \
                       index that is live.\n\nReturns: `documents` 0 with `last_indexed` null \
                       means nothing is indexed yet. `vectors_pending` above 0 means search by \
                       meaning misses those sections until a backfill embeds them. When the index \
                       cannot be read, `error` says why and the counts read 0."
    )]
    async fn rhebok_get_status(
        &self,
        Parameters(args): Parameters<StatusArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let tools = self.clone();
        let out = tokio::task::spawn_blocking(move || tools.status(&args))
            .await
            .unwrap_or_else(|e| StatusOutput {
                version: env!("CARGO_PKG_VERSION").to_string(),
                error: Some(format!("worker panicked: {e}")),
                ..StatusOutput::default()
            });
        let text = serde_json::to_string(&out).unwrap_or_else(|_| "{}".to_string());
        Ok(reply(text, &out))
    }
}
