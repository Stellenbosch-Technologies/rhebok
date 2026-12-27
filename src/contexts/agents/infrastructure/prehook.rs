use crate::shared::domain::prehook_config::Injector;
use crate::shared::infrastructure::prehook_markers::mod_is_running;
use std::path::Path;

pub fn command_hook_injects(injector: Injector, db: &Path, session: Option<&str>) -> bool {
    match injector {
        Injector::Off => false,
        Injector::Command => true,
        Injector::Mod => !session.is_some_and(|s| mod_is_running(db, s)),
    }
}

fn prompt_commands(hooks_json: &serde_json::Value) -> Vec<String> {
    hooks_json["hooks"]["UserPromptSubmit"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|group| group["hooks"].as_array().into_iter().flatten())
        .filter_map(|h| h["command"].as_str())
        .filter(|c| {
            c.contains("hook prompt") && ["rhebok", "br8n", "brain"].iter().any(|n| c.contains(n))
        })
        .map(str::to_string)
        .collect()
}

fn read_json(path: &Path) -> Option<serde_json::Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

pub fn prompt_injectors(claude_home: &Path) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    if let Some(settings) = read_json(&claude_home.join("settings.json")) {
        found.extend(
            prompt_commands(&settings)
                .into_iter()
                .map(|c| format!("settings.json: {c}")),
        );
    }
    let installed = read_json(&claude_home.join("plugins/installed_plugins.json"));
    let plugins = installed
        .as_ref()
        .and_then(|v| v["plugins"].as_object())
        .into_iter()
        .flatten();
    for (name, installs) in plugins {
        for install in installs.as_array().into_iter().flatten() {
            let Some(dir) = install["installPath"].as_str() else {
                continue;
            };
            if let Some(hooks) = read_json(&Path::new(dir).join("hooks/hooks.json")) {
                found.extend(
                    prompt_commands(&hooks)
                        .into_iter()
                        .map(|c| format!("plugin {name}: {c}")),
                );
            }
        }
    }
    found
}
