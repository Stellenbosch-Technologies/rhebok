use crate::contexts::corpus::QueryPriority;
use crate::contexts::embedding::{autostart, local, timed_out};
use crate::contexts::projects::{self, MemoryFilter, Project};
use crate::contexts::retrieval::domain::budget::admitted_by_budget;
use crate::contexts::retrieval::domain::context::{
    build_context, should_retrieve, Context, ContextHit,
};
use crate::contexts::retrieval::domain::follow_up::FollowUp;
use crate::contexts::retrieval::domain::search_report::StageReport;
use crate::contexts::retrieval::infrastructure::project_sources::{mounts_for, scopes_for};
use crate::contexts::retrieval::{Retriever, RetrieverBuilder};
use crate::shared::domain::config::{Config, EmbedBackend, Profile, Surface};
use anyhow::Result;
use std::path::Path;
use std::time::Instant;

#[derive(Default)]
pub struct FoundContext {
    pub context: Context,
    pub follow_ups: Vec<FollowUp>,
}

pub fn find_context(
    cfg: &Config,
    prompt: &str,
    cwd: Option<&Path>,
    profile: &Profile,
    retriever: impl FnOnce() -> Result<RetrieverBuilder>,
) -> FoundContext {
    let started = Instant::now();
    let resolution = cwd.map(|c| projects::resolve(cfg, c)).unwrap_or_default();
    let project = resolution.name().map(str::to_string);
    let untrusted_project_file = resolution
        .untrusted
        .as_ref()
        .map(|p| p.display().to_string());
    if !should_retrieve(prompt) {
        return FoundContext {
            context: Context {
                skipped: Some("the prompt is too short to search on".to_string()),
                project,
                untrusted_project_file,
                ..Context::default()
            },
            follow_ups: Vec::new(),
        };
    }
    let mut mount_notes = Vec::new();
    let scoped = scoped_to_project(
        cfg,
        cwd,
        resolution.project.as_ref(),
        &mut mount_notes,
        retriever,
    );
    let mut found = search_for_prompt(cfg, prompt, profile, scoped);
    let context = &mut found.context;
    context.notes.splice(0..0, mount_notes);
    context.elapsed_ms = started.elapsed().as_millis() as u64;
    context.project = project;
    context.untrusted_project_file = untrusted_project_file;
    found
}

fn scoped_to_project<'a>(
    cfg: &'a Config,
    cwd: Option<&Path>,
    project: Option<&Project>,
    mount_notes: &mut Vec<String>,
    retriever: impl FnOnce() -> Result<RetrieverBuilder> + 'a,
) -> impl FnOnce() -> Result<Retriever> + 'a {
    let wanted = scopes_for(cfg, project);
    let mounts = mounts_for(cfg, project, mount_notes);
    let memory_filter = MemoryFilter {
        cwd: cwd.map(Path::to_path_buf),
        project: project.cloned(),
    };
    move || {
        let wanted = wanted?;
        Ok(retriever()?
            .with_scope(&Config::db_path(), &wanted)
            .with_memory_filter(memory_filter)
            .with_mounts(mounts)
            .build()?)
    }
}

fn search_for_prompt(
    cfg: &Config,
    prompt: &str,
    profile: &Profile,
    retriever: impl FnOnce() -> Result<Retriever>,
) -> FoundContext {
    let surface = cfg.surface(Surface::Hook);
    let _priority = QueryPriority::announce(&Config::db_path());
    let (relevant, report) = match retriever()
        .and_then(|r| r.search_gated_with_report(prompt, profile, surface.threshold))
    {
        Ok(found) => found,
        Err(e) => return unavailable(cfg, &e),
    };
    let injected = admitted_by_budget(&relevant, surface.max_tokens);
    let own = relevant[..injected]
        .iter()
        .filter(|h| h.mount.is_none())
        .map(|h| h.doc_id.clone())
        .collect();
    FoundContext {
        context: Context {
            block: build_context(&relevant, surface.max_tokens),
            hits: relevant[..injected].iter().map(ContextHit::from).collect(),
            notes: degradation_notes(profile, &report),
            budget_ms: profile.budget_ms,
            ..Context::default()
        },
        follow_ups: vec![FollowUp::RecordUsage(own)],
    }
}

/// The hook exits 0 no matter what, so a pipeline that silently
/// stopped running a stage looks exactly like an honest no-match.
/// stdout carries the hook's JSON contract, so stderr — wherever
/// the invoking process (Claude Code, or a shell during manual
/// testing) sends it — is the only place a human can see this
/// happened. Unlike `run_session_start`'s indexer subprocess, this
/// process's own stderr is not redirected to `db.log`.
fn degradation_notes(profile: &Profile, report: &StageReport) -> Vec<String> {
    let mut notes = Vec::new();
    if report.degraded {
        notes.push(format!(
            "rhebok: retrieval degraded — budget {}ms exceeded, ran only [{}]",
            profile.budget_ms,
            report.stages_run.join("+")
        ));
    }
    // A pack published before any embedding has
    // postings but no vectors (`Manifest::rows_with_vectors == 0`,
    // `Pack::has_vectors() == false`). Vector search answers empty
    // rather than erroring, so this is the only way the loss is
    // visible — see `StageReport::vectors_unavailable`.
    if let Some(reason) = &report.vectors_unavailable {
        notes.push(format!(
            "rhebok: retrieval degraded — vectors unavailable, ran bm25-only ({reason})"
        ));
    }
    if let Some(reason) = &report.memory_unavailable {
        notes.push(format!(
            "rhebok: memory unavailable — {reason}; run `rhebok memory rebuild`"
        ));
    }
    if let Some(reason) = &report.rerank_unavailable {
        notes.push(format!(
            "rhebok: reranker unavailable, kept the usual order — {reason}"
        ));
    }
    notes
}

fn unavailable(cfg: &Config, e: &anyhow::Error) -> FoundContext {
    if autostart::would_help(&cfg.embed, e) {
        return FoundContext {
            follow_ups: vec![FollowUp::StartOllama],
            ..FoundContext::default()
        };
    }
    if cfg.embed.remote.is_some() && timed_out(e) {
        return FoundContext {
            follow_ups: vec![FollowUp::LoadRemoteModel {
                failure: format!("{e:#}"),
            }],
            ..FoundContext::default()
        };
    }
    FoundContext {
        context: Context {
            notes: vec![why_unavailable(cfg, e)],
            ..Context::default()
        },
        follow_ups: Vec::new(),
    }
}

fn why_unavailable(cfg: &Config, e: &anyhow::Error) -> String {
    if local::files_missing(e) {
        return local::MODEL_FILES_MISSING_NOTE.to_string();
    }
    if let Some(reason) = local::failed_to_load(e) {
        return local::load_failed_note(&reason);
    }
    if local::starting(e) {
        return local::LOADING_NOTE.to_string();
    }
    if cfg.embed.backend == EmbedBackend::Local && timed_out(e) {
        return format!(
            "rhebok: retrieval unavailable — the local embed process did not answer in time; \
             see db.log ({e:#})"
        );
    }
    format!("rhebok: retrieval unavailable — {e:#}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROMPT: &str = "what did we decide about the build tooling";

    fn refused_connection() -> anyhow::Error {
        reqwest::blocking::get("http://127.0.0.1:1/")
            .expect_err("nothing listens on port 1")
            .into()
    }

    fn found_when_the_search_fails(cfg: &Config, e: anyhow::Error) -> FoundContext {
        find_context(cfg, PROMPT, None, &Profile::tier(1), || Err(e))
    }

    #[test]
    fn an_unreachable_ollama_is_left_as_work_to_do_and_not_started_by_the_query() {
        let found = found_when_the_search_fails(&Config::default(), refused_connection());
        assert_eq!(found.follow_ups, [FollowUp::StartOllama]);
        assert!(found.context.notes.is_empty(), "{:?}", found.context.notes);
        assert!(found.context.block.is_none());
    }

    #[test]
    fn any_other_failure_is_told_and_leaves_nothing_to_do() {
        let found = found_when_the_search_fails(&Config::default(), anyhow::anyhow!("no index"));
        assert!(found.follow_ups.is_empty());
        assert_eq!(
            found.context.notes,
            ["rhebok: retrieval unavailable — no index"]
        );
    }

    #[test]
    fn a_prompt_too_short_to_search_on_never_opens_a_retriever() {
        let found = find_context(&Config::default(), "yes", None, &Profile::tier(1), || {
            panic!("a short prompt must not open the index")
        });
        assert!(found.context.skipped.is_some());
        assert!(found.follow_ups.is_empty());
    }
}
