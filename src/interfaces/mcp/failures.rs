use super::hits::HitsOutput;
use super::RhebokTools;
use crate::contexts::embedding;
use crate::shared::infrastructure::{pack, store};

pub(super) const NOTHING_INDEXED: &str =
    "nothing is indexed yet. Run `rhebok index`, or call rhebok_update_index, then search again";

impl RhebokTools {
    pub fn format_search_failure(e: anyhow::Error) -> String {
        Self::search_failure(e).0
    }

    pub fn search_failure(e: anyhow::Error) -> (String, HitsOutput) {
        eprintln!("rhebok: knowledge base unavailable — {e:#}");
        Self::cannot_search(Self::why_search_failed(&e))
    }

    pub(super) fn why_search_failed(e: &anyhow::Error) -> String {
        if e.downcast_ref::<store::NoIndex>().is_some() {
            return NOTHING_INDEXED.to_string();
        }
        if let Some(embed) = e.downcast_ref::<embedding::EmbedUnavailable>() {
            let what = if embedding::timed_out(&embed.0) {
                "the embedding server did not answer in time"
            } else if embedding::unreachable(&embed.0) {
                "the embedding server is not reachable"
            } else {
                "the embedding server could not embed the query"
            };
            return format!(
                "embedding model unavailable — {what}, and the query must be embedded to search \
                 ({:#}). Try again once the embedding server answers",
                embed.0
            );
        }
        if let Some(refused) = e.downcast_ref::<pack::PackRefused>() {
            return refused.to_string();
        }
        format!("{e:#}")
    }

    pub(super) fn cannot_search(why: String) -> (String, HitsOutput) {
        let message = format!(
            "Could not search the knowledge base: {why}. This is not a no-match: it says \
             nothing about whether the user has notes on the subject."
        );
        (message.clone(), HitsOutput::refused(message))
    }
}
