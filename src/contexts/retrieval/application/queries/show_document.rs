use crate::contexts::retrieval::infrastructure::indexed_documents::detail_of;
use crate::shared::domain::config::Config;
use crate::shared::domain::dashboard_error::DashboardError;
use crate::shared::domain::document_detail::DocumentDetail;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(untagged)]
pub enum Document {
    Found(DocumentDetail),
    Missing { error: String },
}

pub fn show_document(cfg: &Config, id: &str) -> Result<Document, DashboardError> {
    if id.trim().is_empty() {
        return Ok(Document::Missing {
            error: "missing id".to_string(),
        });
    }
    Ok(match detail_of(cfg, id)? {
        Some(d) => Document::Found(d),
        None => Document::Missing {
            error: "unknown document".to_string(),
        },
    })
}
