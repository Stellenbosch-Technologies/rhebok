use crate::contexts::evaluation::domain::bench_report::{render_memory_section, MemoryOutcome};
use crate::contexts::evaluation::domain::golden_set::MemoryCase;
use crate::contexts::{embedding, memory, retrieval};
use crate::shared::domain::config::{Config, Profile, Surface};
use crate::shared::infrastructure::pack;
use anyhow::Result;
use std::path::Path;

pub fn memory_section(cfg: &Config, cases: &[MemoryCase], gate: f32) -> Result<String> {
    let root = std::env::temp_dir().join(format!("rhebok-bench-memory-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let section = memory_section_at(&root, cfg, cases, gate);
    let _ = std::fs::remove_dir_all(&root);
    section
}

fn memory_section_at(root: &Path, cfg: &Config, cases: &[MemoryCase], gate: f32) -> Result<String> {
    for c in cases {
        let kind = memory::MemoryKind::parse(&c.kind).ok_or_else(|| {
            anyhow::anyhow!(
                "memory_case kind `{}` is not lesson, fact or episode",
                c.kind
            )
        })?;
        let embedder = embedding::for_config(&cfg.embed)?;
        let repository = memory::MemoryRepository::at(root);
        let save = memory::SaveMemory::builder(kind, c.text.clone(), memory::Origin::User).build();
        let outcome =
            memory::SaveMemoryHandler::new(&repository, embedder.as_ref(), cfg).handle(save)?;
        match outcome {
            memory::Outcome::Saved { .. } | memory::Outcome::Replaced { .. } => {}
            other => anyhow::bail!(
                "memory_case `{}` was not stored ({}), so its queries would report a \
                 retrieval miss that is really a golden-set problem",
                c.text.chars().take(60).collect::<String>(),
                other.describe(kind)
            ),
        }
    }
    let model_id = embedding::for_config(&cfg.embed)?.model_id();
    let pack = pack::Pack::open(&memory::pack_dir(root), &model_id, cfg.embed.dimensions)?;
    let profile = Profile::tier(1);
    let retriever = retrieval::configured_for_profile(cfg, Surface::Hook, &profile)?
        .with_memory(Ok(Some(pack)), cfg.memory.clone())
        .build()?;
    let mut rows = Vec::new();
    for c in cases {
        let id = memory::memory_id(memory::MemoryKind::parse(&c.kind).unwrap(), &c.text);
        for (q, negative) in c
            .queries
            .iter()
            .map(|q| (q, false))
            .chain(c.negatives.iter().map(|q| (q, true)))
        {
            let hits = retriever.search(q, &profile)?;
            let best = hits
                .iter()
                .filter(|h| memory::id_from_uri(&h.uri) == Some(id.as_str()))
                .map(|h| h.relevance.value())
                .fold(0.0f32, f32::max);
            rows.push(MemoryOutcome {
                text: c.text.clone(),
                query: q.clone(),
                hit: best >= gate,
                negative,
                relevance: best,
            });
        }
    }
    Ok(render_memory_section(&rows, gate))
}
