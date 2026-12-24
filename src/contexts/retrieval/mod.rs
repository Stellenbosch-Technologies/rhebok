mod application;
mod domain;
mod infrastructure;

pub use application::commands::provide_context::{
    provide_context, provide_context_for_prehook, provide_context_with,
};
pub use application::commands::run_follow_ups::run_follow_ups;
pub use application::queries::list_related::list_related;
pub use application::queries::search_knowledge::{search_knowledge, FoundKnowledge};
pub use application::queries::{explain_search, find_sections, reach_of_memory, show_document};
pub use domain::follow_up::FollowUp;
pub use domain::search_report::{Boost, Explain, HitSummary, StageReport, StageTrace};
pub use domain::{budget, context, fusion};
pub use infrastructure::open_retriever::{
    configured_for_profile, configured_for_prompt_hook, configured_from_opened, ready_for_cli,
    retrieve_for, retrieve_for_profile, retrieve_for_terminal,
};
pub use infrastructure::project_sources::scopes_for;
pub(crate) use infrastructure::retriever::needs_query_embed;
pub use infrastructure::retriever::{Retriever, RetrieverBuilder, MAX_RESULTS};
pub use infrastructure::{connected, rare, rerank};
