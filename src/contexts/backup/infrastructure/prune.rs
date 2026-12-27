use crate::contexts::backup::manifest::{
    self, blob_key, index_key, memory_key, LatestPointer, Manifest,
};
use crate::contexts::backup::remote::Remote;
use anyhow::{Context, Result};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PruneStats {
    pub manifests_deleted: usize,
    pub blobs_deleted: usize,
    pub index_deleted: usize,
    pub memory_deleted: usize,
}

pub fn prune(
    remote: &dyn Remote,
    keep_generations: usize,
    keep_index: usize,
) -> Result<PruneStats> {
    let (latest, mut generations): (Vec<String>, Vec<String>) = remote
        .list("manifest/")
        .context("could not list generations; nothing was deleted")?
        .into_iter()
        .map(|o| o.key)
        .partition(|k| k == Manifest::latest_key());
    generations.sort();
    generations.reverse();

    let pointed_at = match latest.first() {
        None => None,
        Some(key) => {
            let raw = remote
                .get_bytes(key)
                .with_context(|| format!("could not read {key}; nothing was deleted"))?;
            let pointer: LatestPointer = serde_json::from_slice(&raw)
                .with_context(|| format!("could not parse {key}; nothing was deleted"))?;
            Some(pointer.generation)
        }
    };
    let mut survivors = Vec::new();
    let mut doomed = Vec::new();
    for (rank, generation) in generations.into_iter().enumerate() {
        if rank < keep_generations.max(1) || pointed_at.as_ref() == Some(&generation) {
            survivors.push(generation);
        } else {
            doomed.push(generation);
        }
    }

    let mut live_blobs = std::collections::HashSet::new();
    let mut live_index = Vec::new();
    let mut live_memory = std::collections::HashSet::new();
    for generation in &survivors {
        let raw = remote
            .get_bytes(generation)
            .with_context(|| format!("could not read {generation}; nothing was deleted"))?;
        let m = manifest::decode(&raw)
            .with_context(|| format!("could not parse {generation}; nothing was deleted"))?;
        let key_id = m.encryption.as_ref().map(|e| e.key_id.as_str());
        for f in &m.files {
            live_blobs.insert(blob_key(key_id, &f.hash));
        }
        if let Some(memory) = &m.memory {
            live_memory.insert(memory_key(key_id, &memory.hash));
        }
        if let Some(ix) = &m.index {
            let object = index_key(key_id, &ix.hash);
            if !live_index.contains(&object) {
                live_index.push(object);
            }
        }
    }
    live_index.truncate(keep_index.max(1));

    let all_blobs = remote
        .list("blobs/")
        .context("could not list blobs; nothing was deleted")?;
    let all_index = remote
        .list("index/")
        .context("could not list index snapshots; nothing was deleted")?;
    let all_memory = remote
        .list("memory/")
        .context("could not list memory snapshots; nothing was deleted")?;

    let mut stats = PruneStats::default();
    for generation in &doomed {
        remote.delete(generation)?;
        stats.manifests_deleted += 1;
    }
    for object in all_blobs
        .into_iter()
        .filter(|o| !live_blobs.contains(&o.key))
    {
        remote.delete(&object.key)?;
        stats.blobs_deleted += 1;
    }
    for object in all_index
        .into_iter()
        .filter(|o| !live_index.contains(&o.key))
    {
        remote.delete(&object.key)?;
        stats.index_deleted += 1;
    }
    for object in all_memory
        .into_iter()
        .filter(|o| !live_memory.contains(&o.key))
    {
        remote.delete(&object.key)?;
        stats.memory_deleted += 1;
    }
    Ok(stats)
}
