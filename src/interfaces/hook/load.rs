use crate::contexts::embedding;
use crate::shared::domain::config::Config;

pub(super) fn run_load(cfg: &Config) {
    let started = std::time::Instant::now();
    let outcome =
        embedding::for_config(&cfg.embed).and_then(|e| e.embed_documents(&["warm".to_string()]));
    match outcome {
        Ok(_) => eprintln!(
            "rhebok: remote embedding model loaded in {:.1}s",
            started.elapsed().as_secs_f64()
        ),
        Err(e) => eprintln!("rhebok: loading the remote embedding model failed — {e:#}"),
    }
}
