use super::reply::{output_schema, reply};
use super::RhebokTools;
use crate::contexts::{embedding, memory};
use crate::shared::domain::config::Config;
use anyhow::Result;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ErrorData};
use rmcp::{schemars, tool, tool_router};

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct RememberArgs {
    /// "lesson" (a rule the user taught you), "fact" (something durable about the user or their setup) or "episode" (what happened, with the decision and why).
    pub kind: String,
    /// One to three sentences, 10 to 2000 characters, in the user's own intent.
    pub text: String,
    /// Optional short title. Defaults to the first sentence.
    pub title: Option<String>,
    /// "global" for a rule that applies everywhere, or an absolute project path. Omit to scope to the current project.
    pub scope: Option<String>,
    /// 0-100. Use 100 only when the user said it explicitly; the default is 80.
    pub confidence: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RememberStatus {
    Saved,
    Replaced,
    Duplicate,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct ReplacedMemory {
    /// The id of the memory this save replaced. It no longer exists.
    pub id: String,
    /// The replaced memory's title.
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct RememberOutput {
    /// "saved" and "replaced" wrote the memory; "duplicate" wrote nothing because the same memory already exists; "rejected" wrote nothing, see `reason`.
    pub status: RememberStatus,
    /// The memory's kind. Null when `kind` was not lesson, fact or episode.
    pub kind: Option<String>,
    /// The saved memory's id, or for a duplicate the id of the memory that already says it. Null when rejected.
    pub id: Option<String>,
    /// The near-duplicate this save replaced, when status is "replaced".
    pub replaced: Option<ReplacedMemory>,
    /// Why nothing was saved, when status is "rejected".
    pub reason: Option<String>,
}

impl RememberOutput {
    pub fn from_outcome(kind: memory::MemoryKind, outcome: &memory::Outcome) -> Self {
        use crate::contexts::memory::Outcome;
        let written = |status, id: &str| Self {
            status,
            kind: Some(kind.as_str().to_string()),
            id: Some(id.to_string()),
            replaced: None,
            reason: None,
        };
        match outcome {
            Outcome::Saved { id } => written(RememberStatus::Saved, id),
            Outcome::Replaced {
                id,
                previous,
                previous_title,
            } => Self {
                replaced: Some(ReplacedMemory {
                    id: previous.clone(),
                    title: previous_title.clone(),
                }),
                ..written(RememberStatus::Replaced, id)
            },
            Outcome::Duplicate { of } => written(RememberStatus::Duplicate, of),
            Outcome::Rejected(why) => Self::rejected(Some(kind), why.clone()),
        }
    }

    pub fn rejected(kind: Option<memory::MemoryKind>, reason: String) -> Self {
        Self {
            status: RememberStatus::Rejected,
            kind: kind.map(|k| k.as_str().to_string()),
            id: None,
            replaced: None,
            reason: Some(reason),
        }
    }
}

fn save_memory(cfg: &Config, save: memory::SaveMemory) -> Result<memory::Outcome> {
    use crate::contexts::memory::{MemoryRepository, SaveMemoryHandler};
    let embedder = embedding::for_config(&cfg.embed)?;
    let repository = MemoryRepository::at_default_root();
    SaveMemoryHandler::new(&repository, embedder.as_ref(), cfg).handle(save)
}

pub fn resolve_remember(args: RememberArgs, cwd: &std::path::Path) -> Result<memory::SaveMemory> {
    let kind = memory::MemoryKind::parse(&args.kind).ok_or_else(|| {
        anyhow::anyhow!("kind must be lesson, fact or episode, got `{}`", args.kind)
    })?;
    let project = match args.scope.as_deref().map(str::trim) {
        Some("global") => None,
        Some(path) if !path.is_empty() => Some(std::path::PathBuf::from(path)),
        _ => Some(cwd.to_path_buf()),
    };
    Ok(
        memory::SaveMemory::builder(kind, args.text, memory::Origin::Claude)
            .title(args.title)
            .project(project)
            .confidence(args.confidence.unwrap_or(80).min(100))
            .build(),
    )
}

#[tool_router(router = save_memory_tool, vis = "pub(super)")]
impl RhebokTools {
    #[tool(
        title = "Save a memory",
        annotations(
            title = "Save a memory",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        ),
        output_schema = output_schema::<RememberOutput>(),
        description = "Save a memory that later sessions see: a lesson (a correction or a rule \
                       the user gave you), a fact (something durable about the user or their \
                       setup) or an episode (what happened and what was decided).\n\nUse it when \
                       the user corrects you, states a preference, or asks you to remember \
                       something. Do not use it for what their notes already say, which \
                       rhebok_search_knowledge finds, or for details that matter only in this \
                       conversation. To see what is saved, use rhebok_list_memories; to remove a \
                       memory, use rhebok_delete_memory.\n\nParameters: write `text` as the rule \
                       or fact itself, in one to three sentences that make sense with no \
                       conversation around them, for example \"Never commit with the personal \
                       email; use the noreply address.\" `scope` defaults to the current project; \
                       pass \"global\" only for a rule the user means everywhere. Leave \
                       `confidence` at 80, and use 100 only when the user stated the rule \
                       outright; a memory you save below the configured floor (80 by default) is \
                       refused.\n\nBehavior: the text is sent to the configured embedding server, \
                       so a save fails while that server is unreachable; the memory itself stays \
                       on this machine. A memory almost the same as one of the same kind and scope \
                       (cosine similarity 0.94 or more by default) replaces it, and the replaced \
                       memory is deleted with no undo. Lessons appear at the start of every session in \
                       their project; every kind can be retrieved on later prompts.\n\nReturns: \
                       `status` saved, replaced, duplicate or rejected; the memory's `id`, which \
                       rhebok_delete_memory takes; the id and title of a memory it replaced; and \
                       `reason` when nothing was saved."
    )]
    async fn rhebok_save_memory(
        &self,
        Parameters(args): Parameters<RememberArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let config = self.config.clone();
        let (text, out) = tokio::task::spawn_blocking(move || {
            let cwd = std::env::current_dir().unwrap_or_default();
            match resolve_remember(args, &cwd) {
                Ok(r) => {
                    let kind = r.kind;
                    match save_memory(&config, r) {
                        Ok(outcome) => (
                            outcome.describe(kind),
                            RememberOutput::from_outcome(kind, &outcome),
                        ),
                        Err(e) => {
                            eprintln!("rhebok: rhebok_save_memory failed — {e:#}");
                            (
                                format!("Not saved: {e}"),
                                RememberOutput::rejected(Some(kind), format!("{e:#}")),
                            )
                        }
                    }
                }
                Err(e) => (
                    format!("Not saved: {e}"),
                    RememberOutput::rejected(None, format!("{e:#}")),
                ),
            }
        })
        .await
        .unwrap_or_else(|e| {
            let why = format!("worker panicked: {e}");
            (
                format!("Not saved: {why}"),
                RememberOutput::rejected(None, why),
            )
        });
        Ok(reply(text, &out))
    }
}
