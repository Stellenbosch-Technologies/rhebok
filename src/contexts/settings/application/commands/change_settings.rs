use crate::contexts::settings::infrastructure::edit::{self, Outcome};
use crate::shared::domain::config_patch::Patch;
use anyhow::Result;
use std::path::Path;

pub fn change_settings(path: &Path, expected_etag: Option<&str>, patch: &Patch) -> Result<Outcome> {
    edit::update(path, expected_etag, patch)
}
