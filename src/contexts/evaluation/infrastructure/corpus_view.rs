use crate::contexts::evaluation::domain::golden_check::{CorpusView, Doc};
use crate::shared::domain::config::Config;
use crate::shared::infrastructure::store::IndexReader;
use std::path::PathBuf;

/// Enumerate the corpus, or say why not.
///
/// `IndexReader::open` never creates, which is the reader contract; a
/// missing index, a store that will not open, and a store that will not answer
/// are three different reasons and all three are reported as text rather than
/// folded into an empty list.
pub fn corpus_view(cfg: &Config) -> CorpusView {
    let db = Config::db_path();
    let store = match IndexReader::open(&db, cfg.embed.dimensions) {
        Ok(s) => s,
        Err(e) => {
            return CorpusView::Unavailable {
                reason: format!("{e:#}"),
            }
        }
    };
    match store.all_doc_keys() {
        Ok(keys) => CorpusView::Enumerated(
            keys.into_iter()
                .map(|(_id, title, uri)| Doc { uri, title })
                .collect(),
        ),
        Err(e) => CorpusView::Unavailable {
            reason: format!("{e:#}"),
        },
    }
}

/// Where `init` writes.
///
/// NOT `golden_path()`, and the difference is load-bearing: `golden_path` falls
/// back to the repo's `tests/golden.toml` when no file exists beside the
/// config, so an `init` that wrote there would overwrite a checked-in fixture
/// with the developer's own corpus on the first run inside this repository.
/// `init` writes where `golden_path` will START looking — `RHEBOK_GOLDEN` if
/// set, otherwise beside the config — which is the location that makes the new
/// file the one `bench` picks up.
pub fn init_path() -> PathBuf {
    if let Ok(p) = std::env::var("RHEBOK_GOLDEN") {
        return PathBuf::from(p);
    }
    Config::config_path().with_file_name("golden.toml")
}

pub(crate) fn open_corpus(cfg: &Config) -> Option<IndexReader> {
    IndexReader::open(&Config::db_path(), cfg.embed.dimensions).ok()
}
