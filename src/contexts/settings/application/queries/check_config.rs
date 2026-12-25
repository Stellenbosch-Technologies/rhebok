use crate::contexts::settings::infrastructure::check::check as check_text;
use crate::contexts::settings::infrastructure::edit::{new_errors, patched_text, read_document};
use crate::contexts::settings::infrastructure::file_only::file_only_change;
use crate::shared::domain::config_patch::Patch;
use crate::shared::domain::dashboard_error::DashboardError;
use crate::shared::domain::field_error::FieldError;
use std::path::Path;

#[derive(Debug, Clone, serde::Deserialize)]
pub struct ConfigCheck {
    #[serde(default)]
    pub set: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    pub unset: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ConfigChecked {
    pub errors: Vec<FieldError>,
    pub blocking: Vec<FieldError>,
}

pub fn check_config(path: &Path, req: ConfigCheck) -> Result<ConfigChecked, DashboardError> {
    let patch = match Patch::from_json(&req.set, &req.unset) {
        Ok(patch) => patch,
        Err(errors) => {
            return Ok(ConfigChecked {
                blocking: errors.clone(),
                errors,
            })
        }
    };
    let current = read_document(path).map_err(DashboardError::internal)?;
    if let Some(refused) = file_only_change(current.as_deref(), &patch) {
        return Ok(ConfigChecked {
            blocking: vec![refused.clone()],
            errors: vec![refused],
        });
    }
    let (errors, blocking) = match patched_text(current.as_deref(), &patch) {
        Ok(next) => {
            let errors = check_text(&next);
            let before = current.as_deref().map(check_text).unwrap_or_default();
            let blocking = new_errors(&before, errors.clone());
            (errors, blocking)
        }
        Err(errors) => (errors.clone(), errors),
    };
    Ok(ConfigChecked { errors, blocking })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contexts::settings::infrastructure::file_only::FILE_ONLY;

    fn write(text: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, text).unwrap();
        (dir, path)
    }

    #[test]
    fn the_settings_check_reports_the_refusal_as_blocking() {
        let (_dir, path) = write("");
        let checked = check_config(
            &path,
            ConfigCheck {
                set: serde_json::json!({ "pdf.ocr_command": ["sh"] })
                    .as_object()
                    .cloned()
                    .unwrap(),
                unset: Vec::new(),
            },
        )
        .unwrap();
        assert!(checked.blocking.iter().any(|e| e.path == FILE_ONLY));
    }
}
