use crate::contexts::backup::manifest::{LatestPointer, Manifest};
use crate::contexts::backup::remote::Remote;
use anyhow::{Context, Result};

pub fn resolve_generation(remote: &dyn Remote, want: Option<&str>) -> Result<String> {
    if let Some(generation) = want {
        return Ok(generation.to_string());
    }
    let pointer = remote
        .get_bytes(Manifest::latest_key())
        .ok()
        .and_then(|bytes| serde_json::from_slice::<LatestPointer>(&bytes).ok());
    if let Some(pointer) = pointer {
        return Ok(pointer.generation);
    }
    let mut generations: Vec<String> = remote
        .list("manifest/")
        .context("could not list backup generations")?
        .into_iter()
        .map(|o| o.key)
        .filter(|k| k != Manifest::latest_key())
        .collect();
    generations.sort();
    generations
        .pop()
        .context("this remote holds no backups yet; run `rhebok backup` first")
}

pub(crate) fn generations_newer_than(remote: &dyn Remote, generation: &str) -> Result<usize> {
    Ok(remote
        .list("manifest/")
        .context("could not list backup generations")?
        .into_iter()
        .filter(|o| o.key != Manifest::latest_key() && o.key.as_str() > generation)
        .count())
}
