use crate::shared::domain::lifecycle::Lifecycle;

/// One document's facts for the dashboard's detail panels — everything
/// `/api/graph` deliberately leaves off because that payload is every
/// document in the vault and a detail panel shows exactly one.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DocumentDetail {
    pub id: String,
    pub uri: String,
    pub title: String,
    pub source_type: String,
    pub indexed_at: i64,
    pub chunks: u32,
    pub inbound: u32,
    /// The vault's own free-text `status:`, or `None`. Kept RAW and beside
    /// the derived rung: a panel that shows only `Investigating` cannot tell
    /// a note that said `investigating` from a `proposed` note promoted by an
    /// inbound link, and those are different facts about the document.
    pub status: Option<String>,
    pub lifecycle: Lifecycle,
}
