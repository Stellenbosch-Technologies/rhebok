use crate::contexts::{memory, projects};
use crate::shared::domain::config::Config;

#[derive(Debug, Clone, serde::Serialize)]
pub struct MemoryView {
    #[serde(flatten)]
    pub memory: memory::Memory,
    pub project_name: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Memories {
    pub memories: Vec<MemoryView>,
    pub unavailable: Option<String>,
}

pub fn readable_memories(cfg: &Config) -> Result<Vec<memory::Memory>, String> {
    if !cfg.memory.enabled {
        return Err(memory::DISABLED.to_string());
    }
    memory::ListMemoriesHandler::new(&memory::MemoryReader::at_default_root())
        .handle(&memory::Filter::default())
        .map_err(|e| format!("{e:#}"))
}

fn with_project_names(cfg: &Config, list: Vec<memory::Memory>) -> Vec<MemoryView> {
    list.into_iter()
        .map(|memory| {
            let project_name = memory.facts.project.as_deref().and_then(|p| {
                projects::resolve(cfg, std::path::Path::new(p))
                    .project
                    .map(|project| project.name)
            });
            MemoryView {
                memory,
                project_name,
            }
        })
        .collect()
}

pub fn list(cfg: &Config) -> Memories {
    match readable_memories(cfg) {
        Ok(list) => Memories {
            memories: with_project_names(cfg, list),
            unavailable: None,
        },
        Err(reason) => Memories {
            memories: Vec::new(),
            unavailable: Some(reason),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disabled_memory_store_is_named_rather_than_read_back_as_empty() {
        let mut cfg = crate::shared::domain::config::Config::default();
        cfg.memory.enabled = false;
        let v = list(&cfg);
        assert!(
            v.memories.is_empty(),
            "a disabled store lists nothing: {v:?}"
        );
        assert_eq!(
            v.unavailable.as_deref(),
            Some(crate::contexts::memory::DISABLED),
            "disabled must not look like an empty store, which invites a create the server refuses: {v:?}"
        );
    }
}
