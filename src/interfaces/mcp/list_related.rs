use super::hits::HitsOutput;
use super::reply::{output_schema, reply};
use super::RhebokTools;
use crate::contexts::retrieval;
use anyhow::Result;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ErrorData};
use rmcp::{schemars, tool, tool_router};

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct RelatedArgs {
    /// The `source:` value of a hit from rhebok_search_knowledge or rhebok_get_context, copied exactly (for example `file:///Users/me/notes/adr-0004.md`).
    pub uri: String,
}

#[tool_router(router = list_related_tool, vis = "pub(super)")]
impl RhebokTools {
    #[tool(
        title = "List connected notes",
        annotations(
            title = "List connected notes",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        ),
        output_schema = output_schema::<HitsOutput>(),
        description = "List the documents and sections connected to one document by structure, \
                       not by meaning: the sections after its opening section, the notes it links \
                       to with [[wikilinks]], and the note that replaced it, up to two links \
                       away.\n\nUse it after rhebok_search_knowledge or rhebok_get_context gives \
                       you a starting point, to follow a thread of linked notes. It does not \
                       search: to find a document, use rhebok_search_knowledge; to read one from \
                       start to end, use rhebok_read_document.\n\nParameters: `uri` is the \
                       `source` of a hit, unchanged. Notes have file:// uris and past sessions \
                       claude-session:// or codex-session:// uris. A path without its scheme, or \
                       a uri with spaces encoded as %20, finds nothing.\n\nBehavior: it walks the \
                       link graph stored by the last index run and calls no embedding server. A \
                       link added to a note since then appears only after \
                       rhebok_update_index.\n\nReturns: at most 10 hits, alternating adjacent \
                       sections and linked notes, in the shape rhebok_search_knowledge uses, with \
                       `relevance` always 0. An unknown uri or a document with no links returns \
                       an empty list; `error` is set only when the index cannot be read."
    )]
    async fn rhebok_list_related(
        &self,
        Parameters(args): Parameters<RelatedArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        // See rhebok_search_knowledge: blocking store/HTTP calls must run off the async
        // worker threads.
        let config = self.config.clone();
        let (text, out) = tokio::task::spawn_blocking(move || {
            match retrieval::list_related(&config, &args.uri) {
                Ok(hits) => (Self::format_hits(&hits), HitsOutput::from_hits(&hits)),
                Err(e) => Self::search_failure(e),
            }
        })
        .await
        .unwrap_or_else(|e| {
            Self::search_failure(anyhow::anyhow!("the lookup stopped unexpectedly: {e}"))
        });
        Ok(reply(text, &out))
    }
}
