use super::failures::NOTHING_INDEXED;
use super::hits::HitsOutput;
use super::reply::{output_schema, reply};
use super::RhebokTools;
use crate::contexts::embedding::autostart;
use crate::contexts::retrieval::{self, FollowUp, FoundKnowledge};
use crate::shared::domain::config;
use anyhow::Result;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ErrorData};
use rmcp::{schemars, tool, tool_router};

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct SearchArgs {
    /// What to look for, in natural language: a question or a description of the note, not a single keyword. Exact identifiers (an ADR number, an error string) also match by keyword.
    pub query: String,
    /// Retrieval depth: 0 instant, 1 fast, 2 balanced, 3 thorough (the default), 4 exhaustive. Higher tiers consider more candidates, and tiers 2-4 also follow links between notes, so each step up is slower. Values above 4 are treated as 4.
    pub quality: Option<u8>,
    /// Set true to also get up to 3 notes linked to the best hits, in `connected`. The hits stay the same. Default false.
    pub follow_links: Option<bool>,
}

impl RhebokTools {
    pub fn clamp_quality(q: Option<u8>) -> u8 {
        q.map(|v| v.min(4)).unwrap_or(3)
    }

    pub fn search(&self, query: &str, quality: Option<u8>) -> String {
        self.search_reply(query, quality, false).0
    }

    pub fn search_reply(
        &self,
        query: &str,
        quality: Option<u8>,
        follow_links: bool,
    ) -> (String, HitsOutput) {
        let profile = self.config.tier(Self::clamp_quality(quality));
        // `mcp.threshold` existed in the config, was documented, and was
        // read by nothing — an explicit search returned every candidate
        // however weak. It is deliberately lower than the hook's (0.55 vs
        // 0.70): Claude asked for this list on purpose and can judge a
        // marginal result, where the hook fires unasked and must stay quiet.
        let min = self.config.surface(config::Surface::Mcp).threshold;
        // The MCP surface's weights go with the MCP surface's threshold:
        // weighting happens before the gate, so `[mcp.weights]` is how a
        // strong transcript is allowed to clear 0.55 at all. Under the
        // global 0.45 it would need a 1.22 cosine, which cannot happen.
        // `profile` above is `quality`, which the caller picks per
        // call and can differ from `[mcp] quality`'s configured default.
        // `configured_from_opened` decides store-vs-pack against the tier
        // actually about to run, not the surface's default — see the same
        // reasoning on the dashboard's tier override in `explain_search.rs`.
        let found = self
            .retriever_for(config::Surface::Mcp, &profile)
            .and_then(|r| Ok(r.build()?))
            .and_then(|r| retrieval::search_knowledge(&r, query, &profile, min, follow_links));
        match found {
            Ok(found) => self.present(found),
            Err(e) if autostart::would_help(&self.config.embed, &e) => {
                self.search_failure_starting_ollama(e)
            }
            Err(e) => Self::search_failure(e),
        }
    }

    fn present(&self, found: FoundKnowledge) -> (String, HitsOutput) {
        let FoundKnowledge {
            hits,
            connected,
            links_unavailable,
            report,
            follow_ups,
        } = found;
        if hits.is_empty() && self.nothing_indexed() {
            return Self::cannot_search(NOTHING_INDEXED.to_string());
        }
        let mut notes = Self::degradation_notes(&report);
        notes.extend(links_unavailable.map(|e| {
            format!("Note: linked notes unavailable — {e:#}; run `rhebok index --compact`.")
        }));
        retrieval::run_follow_ups(&self.config.embed, &follow_ups);
        (
            Self::format_search_reply_with_notes(&hits, &connected, &notes),
            HitsOutput::from_hits(&hits)
                .with_connected(&connected)
                .with_notes(notes),
        )
    }

    fn search_failure_starting_ollama(&self, e: anyhow::Error) -> (String, HitsOutput) {
        eprintln!("rhebok: knowledge base unavailable — {e:#}");
        let told = retrieval::run_follow_ups(&self.config.embed, &[FollowUp::StartOllama]);
        Self::cannot_search(format!(
            "{}. The query must be embedded to search, so this says nothing about whether the \
             knowledge base has a match",
            told.join("; ")
        ))
    }
}

#[tool_router(router = search_knowledge_tool, vis = "pub(super)")]
impl RhebokTools {
    #[tool(
        title = "Search the knowledge base",
        annotations(
            title = "Search the knowledge base",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        ),
        output_schema = output_schema::<HitsOutput>(),
        description = "Search the user's own knowledge base (notes, papers, saved articles, past \
                       agent sessions and saved memories) with a query you write. It matches by \
                       meaning and by keyword.\n\nUse it for a follow-up or narrower lookup, or \
                       whenever you need something the user wrote, read or decided before instead \
                       of asking them to repeat it. For the first lookup on a new message, use \
                       rhebok_get_context, which takes the user's message itself. To read a hit's \
                       whole document, use rhebok_read_document; to follow its links, use \
                       rhebok_list_related. When nothing you expected comes back, check \
                       rhebok_get_status.\n\nParameters: write `query` as a question or a \
                       description of the note, such as \"why did we stop using PgBouncer session \
                       mode\". A single keyword ranks worse, but an exact identifier such as \
                       ADR-0004 or an error string still matches. `quality` trades time for \
                       recall: 0 is the fastest, the default 3 usually answers within a second, \
                       and 4 can take about two seconds. Search again at 4 only when the first \
                       pass came back thin. Set `follow_links` to true when one note is unlikely \
                       to hold the whole answer, or when a first search answered only part of the \
                       question; it adds up to 3 notes linked to the best hits.\n\nBehavior: only the query text leaves rhebok, to \
                       the configured embedding server (a local Ollama by default). Hits under \
                       the relevance gate are dropped, so an empty list is a no-match unless `notes` \
                       says retrieval was degraded. When the search cannot run, `error` says why \
                       and what to do, and that is never a no-match.\n\nReturns: at most 10 hits, most relevant first, each \
                       with its `source` uri, heading, page, `relevance` from 0 to 1 and excerpt \
                       text; `connected` holds the linked notes; `notes` explains any retrieval degradation."
    )]
    async fn rhebok_search_knowledge(
        &self,
        Parameters(args): Parameters<SearchArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        // The store and embedder both go through a blocking `reqwest` client;
        // calling that directly on a Tokio worker thread panics ("cannot drop
        // a runtime in a context where blocking is not allowed") because
        // `serve` already runs inside a multi-thread runtime. `spawn_blocking`
        // moves the work to Tokio's blocking pool, where nested blocking calls
        // are expected and safe. Confirmed by reproducing the panic against a
        // live empty index during self-review.
        let tools = self.clone();
        let (text, out) = tokio::task::spawn_blocking(move || {
            tools.search_reply(
                &args.query,
                args.quality,
                args.follow_links.unwrap_or(false),
            )
        })
        .await
        .unwrap_or_else(|e| {
            Self::search_failure(anyhow::anyhow!("the search stopped unexpectedly: {e}"))
        });
        Ok(reply(text, &out))
    }
}
