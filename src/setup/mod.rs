pub mod agents;
pub mod app;
pub mod claude;
pub mod install;
pub mod lmstudio_plugin;
pub mod local;
pub mod migrate;
pub mod model;
pub mod ollama;
pub mod plugin;

pub fn answer_is_yes(line: &str, default_yes: bool) -> bool {
    match line.trim() {
        "" => default_yes,
        "y" | "Y" | "yes" | "YES" => true,
        _ => false,
    }
}
