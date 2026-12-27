use crate::contexts::corpus::entities::Extractor;
use crate::shared::domain::config::Config;
use crate::shared::infrastructure::index_paths::IndexPaths;

pub const EXTRACTOR_STAMP: &str = "entities_extractor";

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExtractionStamp {
    pub extractor: String,
}

pub fn extraction_stamp_path(db: &std::path::Path) -> std::path::PathBuf {
    IndexPaths::of(db).extraction_stamp()
}

pub(crate) fn load_extraction_stamp(db: &std::path::Path) -> Option<ExtractionStamp> {
    std::fs::read_to_string(extraction_stamp_path(db))
        .ok()
        .and_then(|j| serde_json::from_str(&j).ok())
}

pub(crate) fn save_extraction_stamp(db: &std::path::Path, stamp: Option<&ExtractionStamp>) {
    match stamp.and_then(|s| serde_json::to_string(s).ok()) {
        Some(j) => {
            let _ = std::fs::write(extraction_stamp_path(db), j);
        }
        None => {
            let _ = std::fs::remove_file(extraction_stamp_path(db));
        }
    }
}

pub(crate) fn entities_settled(cfg: &Config, db: &std::path::Path) -> bool {
    if !cfg.entities.enabled {
        return true;
    }
    extraction_settled(&Extractor::from_config(cfg), load_extraction_stamp(db))
}

fn extraction_settled(extractor: &Extractor, stamp: Option<ExtractionStamp>) -> bool {
    match stamp {
        Some(stamp) => stamp.extractor == extractor.configured_id(),
        None => false,
    }
}
