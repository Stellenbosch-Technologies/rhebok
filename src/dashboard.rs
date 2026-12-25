pub use crate::interfaces::http::{serve, serve_on, serve_on_with_agents, ConfigSource};

pub mod core {
    pub use crate::shared::domain::dashboard_error::DashboardError;

    pub mod agents {
        pub use crate::contexts::agents::{
            connect_agent as connect, disconnect_agent as disconnect, list_agents as list,
            AgentChanged, AgentList, AgentRequest,
        };
    }
    pub use crate::contexts::corpus::{ignore_preview as ignore, index_runs as index};
    pub use crate::contexts::diagnostics::{graph, stats};
    pub use crate::contexts::installation::{embed_setup as embed, update_runs as update, version};
    pub use crate::contexts::memory::{view_memories as memories, write_requests as memory_write};
    pub mod document {
        pub use crate::contexts::retrieval::show_document::show_document as document;
        pub use crate::contexts::retrieval::show_document::*;
    }
    pub mod search {
        pub use crate::contexts::retrieval::explain_search::explain_search as search;
        pub use crate::contexts::retrieval::explain_search::*;
        pub use crate::contexts::retrieval::reach_of_memory::reach_of_memory as reach;
        pub use crate::contexts::retrieval::reach_of_memory::*;
    }
    pub mod install {
        pub use crate::contexts::diagnostics::{
            show_installation as view, EmbedView, InstallCheckView, InstallConfig, InstallView,
        };
    }
    pub mod config {
        pub use crate::contexts::settings::{
            check_config as check, save_config as save, set_embed_endpoint, show_config as view,
            ConfigCheck, ConfigChecked, ConfigSave, ConfigSaved, ConfigView, EmbedEndpoint,
            EmbedEndpointSaved,
        };
    }
}
