use crate::contexts::embedding;
use crate::contexts::projects::domain::project::{is_transcript, SliceManifest};
use crate::contexts::projects::infrastructure::resolve_project::scope_definitions;
use crate::shared::domain::config;
use crate::shared::domain::project_rules::SLICE_FILE;
use crate::shared::infrastructure::{clock, pack};
use anyhow::{bail, Context as _, Result};
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct ExportPlan {
    pub name: String,
    pub rows: Vec<usize>,
    pub documents: std::collections::BTreeSet<String>,
    pub transcripts_left_out: usize,
}

pub fn plan_export(
    cfg: &config::Config,
    name: &str,
    include_transcripts: bool,
) -> Result<(pack::Pack, ExportPlan)> {
    let db = config::Config::db_path();
    let manifest = pack::manifest::Manifest::read(&db)?;
    let pack = pack::Pack::open(&db, &manifest.model_id, manifest.dims)?;
    let defs = scope_definitions(cfg);
    let def = defs
        .iter()
        .find(|d| d.name == name)
        .ok_or_else(|| anyhow::anyhow!("`{name}` is not a project or `<project>:<slice>`"))?;
    let set = pack::scope::row_set(
        pack::scope::Reader::open(&db)?.as_ref(),
        pack.rows(),
        &[(def.name.clone(), def.hash.clone())],
    )?;
    let mut plan = ExportPlan {
        name: name.to_string(),
        ..ExportPlan::default()
    };
    let mut left_out = std::collections::BTreeSet::new();
    for row in set.iter() {
        let record = pack.record(row)?;
        if !include_transcripts && is_transcript(&record.uri) {
            left_out.insert(record.uri);
            continue;
        }
        plan.documents.insert(record.uri);
        plan.rows.push(row);
    }
    plan.transcripts_left_out = left_out.len();
    Ok((pack, plan))
}

pub fn export(
    cfg: &config::Config,
    name: &str,
    out: &Path,
    include_transcripts: bool,
) -> Result<ExportPlan> {
    let (pack, plan) = plan_export(cfg, name, include_transcripts)?;
    if plan.rows.is_empty() {
        bail!("`{name}` has nothing to export");
    }
    if out.exists() && std::fs::read_dir(out)?.next().is_some() && !out.join(SLICE_FILE).exists() {
        bail!(
            "{} is not empty and is not an earlier export; choose an empty directory",
            out.display()
        );
    }
    std::fs::create_dir_all(out)?;
    let manifest = pack::manifest::Manifest::read(&config::Config::db_path())?;
    let mut rows = Vec::with_capacity(plan.rows.len());
    let mut lifecycles = std::collections::HashMap::new();
    for &row in &plan.rows {
        let record = pack.record(row)?;
        if record.lifecycle != Default::default() {
            lifecycles.insert(record.doc_id.clone(), record.lifecycle);
        }
        let vector = pack.vector(row)?.unwrap_or_default();
        rows.push((record, vector));
    }
    pack::PackBuilder::new(out, &manifest.model_id, manifest.dims)
        .rows(rows)
        .lifecycles(lifecycles)
        .build()?;
    let slice = SliceManifest {
        name: name.to_string(),
        exported_at: clock::now_secs(),
        documents: plan.documents.len(),
        chunks: plan.rows.len(),
        transcripts_left_out: plan.transcripts_left_out,
    };
    std::fs::write(out.join(SLICE_FILE), serde_json::to_string_pretty(&slice)?)?;
    Ok(plan)
}

pub fn read_slice(dir: &Path) -> Result<SliceManifest> {
    let text = std::fs::read_to_string(dir.join(SLICE_FILE))
        .with_context(|| format!("{} is not an exported rhebok slice", dir.display()))?;
    serde_json::from_str(&text).with_context(|| format!("read {}", dir.join(SLICE_FILE).display()))
}

pub fn open_mount(cfg: &config::Config, dir: &Path) -> Result<pack::Pack> {
    read_slice(dir)?;
    let model_id = embedding::for_config(&cfg.embed)?.model_id();
    pack::Pack::open(dir, &model_id, cfg.embed.dimensions).with_context(|| {
        format!(
            "{} cannot be searched here: it must be exported by a rhebok using the same \
             embedding model ({model_id}), analyzer and pack format",
            dir.display()
        )
    })
}
