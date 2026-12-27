use crate::interfaces::hook::prompt::session_id_of;
use crate::shared::domain::config::Config;
use crate::shared::domain::prehook_config;
use crate::shared::infrastructure::prehook_markers;
use std::io::Read;

pub(super) fn run_mod_start(cfg: &Config) {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let session = session_id_of(&input);
    let injector = cfg.prehook.injector;
    let marked = injector == prehook_config::Injector::Mod
        && session.as_deref().is_some_and(|s| {
            prehook_markers::mark_mod_running(&Config::db_path(), s).unwrap_or(false)
        });
    println!(
        "{}",
        serde_json::json!({ "injector": injector.as_str(), "marked": marked })
    );
}
