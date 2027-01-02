use crate::contexts::embedding::local::{self, EMBED_START_WINDOW};
use crate::contexts::embedding::local_model::socket;
use crate::contexts::embedding::openai::{spawn_remote_load, REMOTE_LOAD_WINDOW};
use crate::contexts::embedding::{self, autostart, reranker_server};
use crate::interfaces::hook::session_start::log_line;
use crate::shared::domain::config::{self, Config};
use crate::shared::infrastructure::install_paths;

pub(super) fn start_local_embed_process(cfg: &Config, log: &std::path::Path) -> String {
    if let Err(e) = embedding::for_config(&cfg.embed) {
        return format!("rhebok: SessionStart cannot embed — {e:#}");
    }
    if std::os::unix::net::UnixStream::connect(socket::socket_path()).is_ok() {
        return "rhebok: SessionStart found the local embed process already running".to_string();
    }
    match local::start_server(log) {
        Ok(Some(pid)) => format!(
            "rhebok: SessionStart starting the local embed process in the background — pid {pid}"
        ),
        Ok(None) => format!(
            "rhebok: SessionStart skipped starting the local embed process — one started in the \
             last {}s is still loading",
            EMBED_START_WINDOW.as_secs()
        ),
        Err(e) if local::files_missing(&e) => local::MODEL_FILES_MISSING_NOTE.to_string(),
        Err(e) => match local::failed_to_load(&e) {
            Some(reason) => local::load_failed_note(&reason),
            None => format!("rhebok: SessionStart could not start the local embed process — {e:#}"),
        },
    }
}

pub(super) fn start_the_reranker(cfg: &Config, db: &std::path::Path, log_path: &std::path::Path) {
    let rerank = &cfg.rerank;
    if rerank.is_on()
        && rerank.start_server
        && reranker_server::health(&rerank.url) == reranker_server::Health::Down
    {
        let started = reranker_server::start(rerank, db);
        log_line(
            log_path,
            &format!("rhebok: SessionStart — {}", started.advice()),
        );
    }
}

pub(super) fn start_the_embedder(
    cfg: &Config,
    paths: &install_paths::Paths,
    log_path: &std::path::Path,
) {
    if cfg.embed.backend == config::EmbedBackend::Local {
        log_line(log_path, &start_local_embed_process(cfg, log_path));
    } else if cfg.embed.remote.is_some() {
        match spawn_remote_load(log_path) {
            Ok(Some(pid)) => log_line(
                log_path,
                &format!(
                    "rhebok: SessionStart loading the remote embedding model in the background \
                     — pid {pid}"
                ),
            ),
            Ok(None) => log_line(
                log_path,
                &format!(
                    "rhebok: SessionStart skipped the remote model load — one started in the \
                     last {}s is still running",
                    REMOTE_LOAD_WINDOW.as_secs()
                ),
            ),
            Err(e) => log_line(
                log_path,
                &format!("rhebok: SessionStart could not start the remote model load — {e}"),
            ),
        }
    } else {
        match embedding::for_config(&cfg.embed) {
            Ok(e) => {
                if let Err(err) = e.warm() {
                    if embedding::unreachable(&err) {
                        let started = autostart::start_ollama(&cfg.embed, &paths.db);
                        log_line(
                            log_path,
                            &format!(
                                "rhebok: SessionStart — {}",
                                autostart::unavailable_note(&cfg.embed, &started)
                            ),
                        );
                    }
                }
            }
            Err(e) => log_line(
                log_path,
                &format!("rhebok: SessionStart cannot embed — {e:#}"),
            ),
        }
    }
}
