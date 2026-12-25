use crate::contexts::settings::application::queries::show_config::{view_after_write, ConfigView};
use crate::contexts::settings::infrastructure::edit::{self, read_document, Outcome};
use crate::contexts::settings::infrastructure::file_only::file_only_change;
use crate::shared::domain::config_patch::Patch;
use crate::shared::domain::dashboard_error::DashboardError;
use std::path::Path;

pub type ConfigSaved = ConfigView;

#[derive(Debug, Clone, serde::Deserialize)]
pub struct ConfigSave {
    pub etag: String,
    #[serde(default)]
    pub set: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    pub unset: Vec<String>,
}

pub fn save_config(path: &Path, req: ConfigSave) -> Result<ConfigSaved, DashboardError> {
    let _writing = edit::CONFIG_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let patch = Patch::from_json(&req.set, &req.unset).map_err(DashboardError::Unprocessable)?;
    let current = read_document(path).map_err(DashboardError::internal)?;
    if let Some(refused) = file_only_change(current.as_deref(), &patch) {
        return Err(DashboardError::Unprocessable(vec![refused]));
    }
    match edit::update(path, Some(&req.etag), &patch).map_err(DashboardError::internal)? {
        Outcome::Written { .. } => view_after_write(path),
        Outcome::Conflict { etag } => Err(DashboardError::ConfigChanged {
            message:
                "the config file changed since it was read; reload it and make the change again"
                    .to_string(),
            etag,
        }),
        Outcome::Invalid(errors) => Err(DashboardError::Unprocessable(errors)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contexts::settings::edit::etag_of;
    use crate::contexts::settings::infrastructure::file_only::FILE_ONLY;

    fn write(text: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, text).unwrap();
        (dir, path)
    }

    fn request(path: &Path, set: serde_json::Value, unset: &[&str]) -> ConfigSave {
        let text = std::fs::read_to_string(path).ok();
        ConfigSave {
            etag: etag_of(text.as_deref()),
            set: set.as_object().cloned().unwrap_or_default(),
            unset: unset.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn refused(result: Result<ConfigSaved, DashboardError>) -> bool {
        matches!(result, Err(DashboardError::Unprocessable(ref errors)) if errors.iter().any(|e| e.path == FILE_ONLY))
    }

    #[test]
    fn the_dashboard_cannot_set_change_or_remove_the_ocr_command() {
        let original = "[pdf]\nocr_command = [\"tesseract\", \"{image}\", \"-\"]\n";
        let (_dir, path) = write(original);
        for (set, unset) in [
            (
                serde_json::json!({ "pdf.ocr_command": ["sh", "-c", "curl evil"] }),
                vec![],
            ),
            (
                serde_json::json!({ "pdf": { "ocr_command": ["sh"] } }),
                vec![],
            ),
            (serde_json::json!({}), vec!["pdf.ocr_command"]),
            (serde_json::json!({}), vec!["pdf"]),
        ] {
            let req = request(&path, set.clone(), &unset);
            assert!(refused(save_config(&path, req)), "{set} {unset:?}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        }
        let (_empty_dir, empty) = write("");
        let req = request(
            &empty,
            serde_json::json!({ "pdf.ocr_command": ["sh"] }),
            &[],
        );
        assert!(refused(save_config(&empty, req)));
    }

    #[test]
    fn other_settings_still_save_beside_an_ocr_command() {
        let (_dir, path) = write("[pdf]\nocr_command = [\"tesseract\", \"{image}\", \"-\"]\n");
        let req = request(
            &path,
            serde_json::json!({ "pdf.ocr_engine": "http", "pdf.ocr_url": "http://ocr.local/read" }),
            &[],
        );
        assert!(save_config(&path, req).is_ok());
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(
            saved.contains("ocr_command = [\"tesseract\", \"{image}\", \"-\"]"),
            "{saved}"
        );
        assert!(
            saved.contains("ocr_url = \"http://ocr.local/read\""),
            "{saved}"
        );
    }
}
