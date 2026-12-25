use super::run_follow_ups::run_follow_ups;
use crate::contexts::retrieval::application::queries::find_context::{find_context, FoundContext};
use crate::contexts::retrieval::domain::context::Context;
use crate::contexts::retrieval::infrastructure::open_retriever::configured_for_prompt_hook;
use crate::contexts::retrieval::RetrieverBuilder;
use crate::shared::domain::config::{Config, Profile, Surface};
use crate::shared::domain::prehook_config::Injector;
use crate::shared::infrastructure::prehook_markers::mark_mod_running;
use anyhow::Result;
use std::path::Path;
use std::time::Instant;

pub fn provide_context(cfg: &Config, prompt: &str, cwd: Option<&Path>) -> Context {
    let profile = cfg.profile_for(Surface::Hook);
    provide_context_with(cfg, prompt, cwd, &profile, || {
        configured_for_prompt_hook(cfg, &profile)
    })
}

pub fn provide_context_for_prehook(
    prompt: &str,
    cwd: Option<&Path>,
    session: Option<&str>,
    retriever: impl FnOnce(&Profile) -> Result<RetrieverBuilder>,
) -> Context {
    let cfg = Config::load();
    let injector = cfg.prehook.injector;
    let status_style = Some(cfg.prehook.status.as_str());
    if injector != Injector::Mod {
        return Context {
            skipped: Some(format!("`[prehook] injector` is {}", injector.as_str())),
            injector: Some(injector.as_str()),
            status_style,
            ..Context::default()
        };
    }
    if let Some(s) = session {
        let _ = mark_mod_running(&Config::db_path(), s);
    }
    let profile = cfg.profile_for(Surface::Hook);
    Context {
        injector: Some(injector.as_str()),
        status_style,
        ..provide_context_with(&cfg, prompt, cwd, &profile, || retriever(&profile))
    }
}

pub fn provide_context_with(
    cfg: &Config,
    prompt: &str,
    cwd: Option<&Path>,
    profile: &Profile,
    retriever: impl FnOnce() -> Result<RetrieverBuilder>,
) -> Context {
    let started = Instant::now();
    let FoundContext {
        mut context,
        follow_ups,
    } = find_context(cfg, prompt, cwd, profile, retriever);
    let told = run_follow_ups(&cfg.embed, &follow_ups);
    if !follow_ups.is_empty() {
        context.elapsed_ms = started.elapsed().as_millis() as u64;
    }
    context
        .notes
        .extend(told.into_iter().map(|note| format!("rhebok: {note}")));
    context
}
