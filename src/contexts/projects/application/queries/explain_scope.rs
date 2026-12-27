use crate::contexts::projects::infrastructure::indexed_document::{indexed_document, uri_for};
use crate::contexts::projects::infrastructure::resolve_project::scope_definitions;
use crate::shared::domain::config;
use crate::shared::infrastructure::pack;
use anyhow::Result;

pub fn explain(cfg: &config::Config, target: &str) -> Result<String> {
    use crate::shared::infrastructure::pack::scope::{verdict, Facts, Verdict};
    let uri = uri_for(target);
    let db = config::Config::db_path();
    let doc = indexed_document(&db, cfg.embed.dimensions, &uri)?;
    let defs = scope_definitions(cfg);
    let facts = Facts {
        uri: &doc.uri,
        source_type: &doc.source_type,
        tags: &doc.tags,
    };
    let mut out = format!(
        "{}\n  type: {}, tags: {}\n",
        doc.uri,
        doc.source_type,
        if doc.tags.is_empty() {
            "none".to_string()
        } else {
            doc.tags.join(", ")
        }
    );
    if defs.is_empty() {
        out.push_str("  no projects are defined, so every prompt searches the whole index\n");
    }
    for (i, def) in defs.iter().enumerate() {
        let line = match verdict(&defs, i, &facts) {
            Verdict::In { by: Some(rule) } => format!("in   {} (included by `{rule}`)", def.name),
            Verdict::In { by: None } => format!("in   {} (it has no include rules)", def.name),
            Verdict::Out { reason } => format!("out  {} ({reason})", def.name),
        };
        out.push_str(&format!("  {line}\n"));
    }
    if !pack::scope::current(&db, &defs) {
        out.push_str(
            "  the index's scopes are older than these rules; run `rhebok project rescope`\n",
        );
    }
    Ok(out)
}
