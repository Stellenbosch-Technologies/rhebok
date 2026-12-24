use crate::contexts::corpus::usage;
use crate::contexts::embedding::autostart::{start_ollama, unavailable_note};
use crate::contexts::embedding::openai::{spawn_remote_load, REMOTE_LOAD_WINDOW};
use crate::contexts::retrieval::domain::follow_up::FollowUp;
use crate::shared::domain::config::{Config, EmbedConfig};
use crate::shared::infrastructure::index_paths::IndexPaths;

pub fn run_follow_ups(embed: &EmbedConfig, follow_ups: &[FollowUp]) -> Vec<String> {
    follow_ups.iter().filter_map(|f| run(embed, f)).collect()
}

fn run(embed: &EmbedConfig, follow_up: &FollowUp) -> Option<String> {
    match follow_up {
        FollowUp::RecordUsage(doc_ids) => {
            usage::record(&Config::db_path(), doc_ids);
            None
        }
        FollowUp::StartOllama => Some(unavailable_note(
            embed,
            &start_ollama(embed, &Config::db_path()),
        )),
        FollowUp::LoadRemoteModel { failure } => Some(load_remote_model(failure)),
    }
}

fn load_remote_model(failure: &str) -> String {
    match spawn_remote_load(&IndexPaths::of(Config::db_path()).log()) {
        Ok(Some(pid)) => format!(
            "retrieval unavailable — the embedding endpoint did not answer in \
             time, probably while loading its model; loading it in the background \
             (pid {pid}) for the next prompt ({failure})"
        ),
        Ok(None) => format!(
            "retrieval unavailable — the embedding endpoint did not answer in \
             time; a background load started in the last {}s is still running ({failure})",
            REMOTE_LOAD_WINDOW.as_secs()
        ),
        Err(spawn) => format!(
            "retrieval unavailable — {failure}; could not start a background load: \
             {spawn}"
        ),
    }
}
