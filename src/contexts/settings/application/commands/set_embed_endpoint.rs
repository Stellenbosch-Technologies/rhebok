use crate::contexts::settings::application::queries::show_config::{view_after_write, ConfigView};
use crate::contexts::settings::infrastructure::{edit, ranges};
use crate::shared::domain::dashboard_error::DashboardError;
use crate::shared::domain::field_error::FieldError;
use crate::shared::infrastructure::env_file::{self, MODEL_VAR, TOKEN_VAR, URL_VAR};
use std::path::Path;

pub type EmbedEndpointSaved = ConfigView;

fn present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<Option<String>>, D::Error> {
    <Option<String> as serde::Deserialize>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct EmbedEndpoint {
    #[serde(default, deserialize_with = "present")]
    pub url: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub model: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub token: Option<Option<String>>,
}

fn endpoint_setting(var: &str) -> &'static str {
    match var {
        URL_VAR => "endpoint.url",
        MODEL_VAR => "endpoint.model",
        _ => "embed.token",
    }
}

pub fn set_embed_endpoint(
    path: &Path,
    req: EmbedEndpoint,
) -> Result<EmbedEndpointSaved, DashboardError> {
    let _writing = edit::CONFIG_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let changes: Vec<(&str, Option<String>)> = [
        (URL_VAR, req.url),
        (MODEL_VAR, req.model),
        (TOKEN_VAR, req.token),
    ]
    .into_iter()
    .filter_map(|(var, field)| {
        field.map(|value| {
            let value = value
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty());
            (var, value)
        })
    })
    .collect();
    if changes.is_empty() {
        return view_after_write(path);
    }
    let env_path = env_file::env_path(path);
    let mut merged = env_file::read_lenient(&env_path);
    for (var, value) in &changes {
        match value {
            Some(v) => merged.insert(var.to_string(), v.clone()),
            None => merged.remove(*var),
        };
    }
    let effective = |var: &str| {
        std::env::var(var)
            .ok()
            .filter(|v| !v.is_empty())
            .or_else(|| merged.get(var).cloned())
    };
    let mut errors = Vec::new();
    for (var, value) in &changes {
        if value.as_deref().is_some_and(|v| v.contains(['\n', '\r'])) {
            errors.push(FieldError::new(
                endpoint_setting(var),
                "must be a single line",
            ));
        }
    }
    if let Some(url) = effective(URL_VAR) {
        if let Some(why) = ranges::endpoint_url_problem(&url) {
            errors.push(FieldError::new("endpoint.url", why));
        }
        for var in [MODEL_VAR, TOKEN_VAR] {
            if effective(var).is_none() {
                errors.push(FieldError::new(
                    endpoint_setting(var),
                    "is required while an endpoint URL is set",
                ));
            }
        }
    }
    if !errors.is_empty() {
        return Err(DashboardError::Unprocessable(errors));
    }
    env_file::write_entries(&env_path, &changes).map_err(DashboardError::internal)?;
    view_after_write(path)
}
