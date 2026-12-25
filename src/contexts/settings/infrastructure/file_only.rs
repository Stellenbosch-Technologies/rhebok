use crate::contexts::settings::infrastructure::edit::patched_text;
use crate::shared::domain::config_patch::Patch;
use crate::shared::domain::field_error::FieldError;

pub(crate) const FILE_ONLY: &str = "pdf.ocr_command";

fn ocr_command_in(text: Option<&str>) -> Option<toml::Value> {
    text?
        .parse::<toml::Table>()
        .ok()?
        .get("pdf")?
        .get("ocr_command")
        .cloned()
}

pub(crate) fn file_only_change(current: Option<&str>, patch: &Patch) -> Option<FieldError> {
    let next = patched_text(current, patch).ok()?;
    (ocr_command_in(current) != ocr_command_in(Some(&next))).then(|| {
        FieldError::new(
            FILE_ONLY,
            "runs a program on each scanned page, so it can be changed only in config.toml \
             or with `rhebok config set`, not from the dashboard",
        )
    })
}
