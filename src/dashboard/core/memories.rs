use crate::config::Config;

#[derive(Debug, Clone, serde::Serialize)]
pub struct MemoryView {
    #[serde(flatten)]
    pub memory: crate::contexts::memory::Memory,
    pub project_name: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Memories {
    pub memories: Vec<MemoryView>,
    pub unavailable: Option<String>,
}

pub(super) fn readable_memories(
    cfg: &Config,
) -> Result<Vec<crate::contexts::memory::Memory>, String> {
    if !cfg.memory.enabled {
        return Err(crate::contexts::memory::DISABLED.to_string());
    }
    crate::contexts::memory::ListMemoriesHandler::new(
        &crate::contexts::memory::MemoryReader::at_default_root(),
    )
    .handle(&crate::contexts::memory::Filter::default())
    .map_err(|e| format!("{e:#}"))
}

fn with_project_names(cfg: &Config, list: Vec<crate::contexts::memory::Memory>) -> Vec<MemoryView> {
    list.into_iter()
        .map(|memory| {
            let project_name = memory.facts.project.as_deref().and_then(|p| {
                crate::project::resolve(cfg, std::path::Path::new(p))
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
        let mut cfg = crate::config::Config::default();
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
