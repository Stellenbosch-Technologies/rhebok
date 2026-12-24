mod infrastructure;

pub use infrastructure::open_retriever::{
    ready_for_cli, retrieve_for, retrieve_for_profile, retrieve_for_prompt_hook,
    retrieve_from_opened,
};
