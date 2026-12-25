mod application;
mod domain;
mod infrastructure;

pub use crate::shared::domain::memory_facts::{
    id_from_uri, saved_by, ymd, MemoryFacts, MemoryKind, Origin,
};
pub use application::commands::distill_pending::{
    runs_automatically, DistillPending, DistillPendingHandler, DistillReport,
};
pub use application::commands::distill_session::{DistillSession, DistillSessionHandler};
pub use application::commands::edit_memory::{EditMemory, EditMemoryHandler};
pub use application::commands::forget_memory::{ForgetMemory, ForgetMemoryHandler};
pub use application::commands::import_memories::{
    shared_bulk_embedder, Embedders, ImportMemories, ImportMemoriesHandler,
};
pub use application::commands::promote_memory::{PromoteMemory, PromoteMemoryHandler};
pub use application::commands::rebuild_memories::{RebuildMemoriesHandler, Rebuilt};
pub use application::commands::republish_memory_pack::RepublishMemoryPackHandler;
pub use application::commands::save_memory::{SaveMemory, SaveMemoryBuilder, SaveMemoryHandler};
pub use application::commands::write_requests;
pub use application::queries::count_memories::CountMemoriesHandler;
pub use application::queries::export_memories::ExportMemoriesHandler;
pub use application::queries::list_memories::ListMemoriesHandler;
pub use application::queries::show_lessons::{render_lessons, ShowLessonsHandler};
pub use application::queries::view_memories;
pub use domain::confidence::{meets_confidence_floor, DISABLED};
pub use domain::error::{DistillModelMissing, MemoryAmbiguous, MemoryBusy, MemoryNotFound};
pub use domain::memory::{
    memory_id, summary_title, uri_for, ExportRow, Filter, Memory, Outcome, MAX_TEXT_CHARS,
};
pub use domain::session_digest::{build_prompt, distill_input};
pub use infrastructure::memory_reader::{
    default_root, open_pack, pack_dir, root, store_dir, MemoryReader,
};
#[cfg(feature = "backup")]
pub(crate) use infrastructure::memory_repository::acquire_lock;
pub use infrastructure::memory_repository::MemoryRepository;
pub use infrastructure::quiet_sessions::{candidates, Known};
