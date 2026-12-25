use super::reply::{output_schema, reply};
use super::RhebokTools;
use crate::contexts::retrieval::{self, context};
use crate::shared::domain::config::{self, Profile};
use anyhow::Result;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ErrorData};
use rmcp::{schemars, tool, tool_router};

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct ContextArgs {
    /// The user's message, exactly as they wrote it. Do not summarise or rephrase it: the gate is calibrated against real prompts.
    pub message: String,
    /// Leave unset. Set only by the rhebok-prehook mod: answer without searching unless `[prehook] injector` is `mod`.
    pub prehook: Option<bool>,
    /// Leave unset. The Claude Code session id, sent by the rhebok-prehook mod so the command hook knows the mod is injecting there.
    pub session: Option<String>,
    /// The absolute path of the directory the user is working in. It selects the rhebok project the message belongs to. Omit when unknown.
    pub cwd: Option<String>,
}

impl RhebokTools {
    pub fn context(&self, args: &ContextArgs) -> context::Context {
        let cwd = args.cwd.as_deref().map(std::path::Path::new);
        if args.prehook == Some(true) {
            return retrieval::provide_context_for_prehook(
                &args.message,
                cwd,
                args.session.as_deref(),
                |profile| self.retriever_for(config::Surface::Hook, profile),
            );
        }
        let profile = self.context_profile();
        retrieval::provide_context_with(&self.config, &args.message, cwd, &profile, || {
            self.retriever_for(config::Surface::Hook, &profile)
        })
    }

    fn context_profile(&self) -> Profile {
        let mut profile = self.config.profile_for(config::Surface::Hook);
        profile.budget_ms = Profile::widest_budget(
            profile.budget_ms,
            self.config.profile_for(config::Surface::Mcp).budget_ms,
        );
        profile
    }
}

#[tool_router(router = get_context_tool, vis = "pub(super)")]
impl RhebokTools {
    #[tool(
        title = "Get context for a message",
        annotations(
            title = "Get context for a message",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        ),
        output_schema = output_schema::<context::Context>(),
        description = "Get the excerpts and saved memories that belong with the user's current \
                       message, chosen and size-limited like the automatic prompt hook, with more \
                       time to search. It takes the user's message; rhebok_search_knowledge takes \
                       a query you write.\n\nUse it before answering whenever the message touches \
                       the user's own work: their projects, code, notes, decisions, past \
                       sessions, people or plans. Skip it when the message already contains a \
                       <rhebok-context> block, or when it asks about general knowledge. Use \
                       rhebok_search_knowledge for later, narrower lookups.\n\nParameters: pass \
                       `message` exactly as the user wrote it, typos included. The relevance gate \
                       is calibrated on real prompts, so a summary or a rewrite is judged against \
                       the wrong bar. `cwd` decides which project's memories count, so pass the \
                       working directory whenever you know it. `prehook` and `session` belong to \
                       rhebok's own Claude Code mod: never set them.\n\nBehavior: it embeds the \
                       message through the configured embedding server and usually answers within \
                       a second. It changes nothing in the index or in the saved \
                       memories.\n\nReturns: `block`, ready to read as context, or null when \
                       nothing cleared the gate, which is a normal answer; `hits`, the title and \
                       uri of each excerpt in the block; and `notes`, which says when retrieval \
                       was degraded, for example because the embedding server was unreachable."
    )]
    async fn rhebok_get_context(
        &self,
        Parameters(args): Parameters<ContextArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let tools = self.clone();
        let context = tokio::task::spawn_blocking(move || tools.context(&args))
            .await
            .unwrap_or_else(|e| {
                eprintln!("rhebok: rhebok_get_context worker panicked — {e:#}");
                context::Context::default()
            });
        Ok(reply(context.to_json(), &context))
    }
}
