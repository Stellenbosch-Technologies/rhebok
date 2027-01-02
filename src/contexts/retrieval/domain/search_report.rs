use crate::shared::domain::hit::Hit;

#[derive(Debug, Default)]
pub struct StageReport {
    pub stages_run: Vec<&'static str>,
    pub elapsed_ms: u128,
    /// True when the deadline forced a stage to be skipped.
    pub degraded: bool,
    /// Set when the pack has no vectors at all (`Pack::has_vectors`
    /// is `false` — phase 1 of an asynchronous index, see `Manifest::
    /// rows_with_vectors`). The pipeline still answers from BM25 rather than
    /// failing the whole query; without this, a caller would see the same
    /// empty-vector-stage shape as an honest no-match and have no way to
    /// tell the two apart.
    pub vectors_unavailable: Option<String>,
    pub memory_unavailable: Option<String>,
    pub rerank_unavailable: Option<String>,
    pub reranked_gate: Option<f32>,
    pub rare_terms: Vec<(String, f32)>,
    pub boosts: Vec<Boost>,
    pub entities: Vec<String>,
    pub query_vector: Vec<f32>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Boost {
    pub chunk_id: String,
    pub unboosted: f32,
    pub boosted: f32,
    pub share: f32,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct HitSummary {
    pub chunk_id: String,
    pub doc_id: String,
    pub title: String,
    pub heading: String,
    pub source_type: String,
    pub relevance: f32,
    pub score: f32,
    pub excerpt: String,
    pub memory_kind: Option<String>,
    pub memory_project: Option<String>,
    pub superseded: bool,
    pub superseded_by: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct StageTrace {
    pub name: &'static str,
    pub hits: Vec<HitSummary>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Explain {
    pub stages: Vec<StageTrace>,
    /// Everything that cleared the gate AND survived diversity selection —
    /// the list the hook hands to `context::build_context`.
    pub fused: Vec<HitSummary>,
    pub threshold: f32,
    /// The prefix of `fused` the surface's token budget actually admits: what
    /// the hook really injects. `build_context` stops at `max_tokens`, and
    /// chunks run 1024-2048 chars, so ten gated hits are routinely three or
    /// four injected ones. Both sides count with the same helper
    /// (`hook::fit_to_budget`) so this cannot drift back apart.
    pub injected: Vec<String>,
    pub cut: Option<String>,
    pub degraded: bool,
    pub bm25_unavailable: Option<String>,
    /// See `StageReport::vectors_unavailable`.
    pub vectors_unavailable: Option<String>,
    pub memory_unavailable: Option<String>,
    pub rerank_unavailable: Option<String>,
    pub rare_terms: Vec<(String, f32)>,
    pub boosts: Vec<Boost>,
    pub entities: Vec<String>,
    pub elapsed_ms: u128,
}

/// Chunks run 1024-2048 chars; 1200 is chosen so the dashboard's "why this
/// matched" panel actually shows the matching text instead of cutting a
/// keyword hit off before the word that caused the match. `HitSummary` is
/// consumed only by `Explain` (the dashboard's `/api/search`) — `bench.rs`
/// reads `HitSummary.doc_id`, never `excerpt`, and the prompt hook builds its
/// injected block from `Hit.text` via `budget.rs`/`hook.rs`, not from this
/// field — so this cap affects only what a human sees in the dashboard, never
/// what goes into a prompt.
const EXCERPT_CHARS: usize = 1200;

pub fn summarize(h: &Hit) -> HitSummary {
    let mut excerpt: String = h.text.chars().take(EXCERPT_CHARS).collect();
    if excerpt.len() < h.text.len() {
        excerpt.push('\u{2026}');
    }
    HitSummary {
        chunk_id: h.chunk_id.clone(),
        doc_id: h.doc_id.clone(),
        title: h.title.clone(),
        heading: h.heading_path.clone(),
        source_type: h.source_type.clone(),
        relevance: h.relevance.value(),
        score: h.score.value(),
        excerpt,
        memory_kind: h.memory.as_ref().map(|f| f.kind.as_str().to_string()),
        memory_project: h.memory.as_ref().and_then(|f| f.project.clone()),
        superseded: h.is_superseded(),
        superseded_by: h.superseded_by.as_ref().map(|s| s.title.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::domain::hit::Successor;
    use crate::shared::domain::hit_builder::HitBuilder;
    use crate::shared::domain::lifecycle::Lifecycle;
    use crate::shared::domain::memory_facts::{MemoryFacts, MemoryKind, Origin};

    #[test]
    fn a_summary_says_that_a_note_was_replaced_and_names_the_newer_one() {
        let named = summarize(&Hit {
            superseded_by: Some(Successor {
                title: "Tide app".into(),
                uri: "file:///notes/tide-app.md".into(),
            }),
            ..HitBuilder::new("old:0").build()
        });
        assert!(named.superseded);
        assert_eq!(named.superseded_by.as_deref(), Some("Tide app"));

        let by_status = summarize(&Hit {
            lifecycle: Lifecycle::Superseded,
            ..HitBuilder::new("old:0").build()
        });
        assert!(by_status.superseded);
        assert_eq!(by_status.superseded_by, None);

        let current = summarize(&HitBuilder::new("new:0").build());
        assert!(!current.superseded);
        assert_eq!(current.superseded_by, None);
    }

    #[test]
    fn a_summary_of_a_memory_names_the_project_it_was_saved_for() {
        let saved_for = |project: Option<&str>| {
            summarize(&Hit {
                memory: Some(MemoryFacts {
                    kind: MemoryKind::Lesson,
                    created: 0,
                    project: project.map(str::to_string),
                    origin: Origin::User,
                    confidence: 100,
                    session: None,
                    source_hash: None,
                    source_stamp: None,
                }),
                ..HitBuilder::new("memory:0").build()
            })
            .memory_project
        };
        assert_eq!(saved_for(Some("/code/shop")).as_deref(), Some("/code/shop"));
        assert_eq!(saved_for(None), None);
        assert_eq!(
            summarize(&HitBuilder::new("note:0").build()).memory_project,
            None
        );
    }
}
