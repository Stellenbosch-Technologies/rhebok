use super::RhebokTools;
use crate::contexts::embedding::{self, Embedder};
use crate::contexts::retrieval::rerank::Reranking;
use crate::contexts::{memory, retrieval};
use crate::shared::domain::config::{self, Config, Profile};
use crate::shared::infrastructure::pack::{self, Pack};
use anyhow::Result;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
struct ManifestStamp {
    dev: u64,
    ino: u64,
    mtime: i64,
    mtime_nsec: i64,
    len: u64,
}

impl ManifestStamp {
    fn of(dir: &Path) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(dir.join(pack::manifest::MANIFEST_FILE)).ok()?;
        Some(Self {
            dev: m.dev(),
            ino: m.ino(),
            mtime: m.mtime(),
            mtime_nsec: m.mtime_nsec(),
            len: m.len(),
        })
    }
}

struct OpenedPack {
    stamp: Option<ManifestStamp>,
    pack: Option<Arc<Pack>>,
}

impl OpenedPack {
    fn reuse_or_open(
        slot: &mut Option<OpenedPack>,
        dir: &Path,
        open: impl FnOnce() -> Result<Option<Pack>>,
    ) -> Result<Option<Arc<Pack>>> {
        let stamp = ManifestStamp::of(dir);
        if let Some(held) = slot.as_ref().filter(|held| held.stamp == stamp) {
            return Ok(held.pack.clone());
        }
        *slot = None;
        let pack = open()?.map(Arc::new);
        *slot = Some(OpenedPack {
            stamp,
            pack: pack.clone(),
        });
        Ok(pack)
    }
}

struct OpenedPacks {
    embedder: Arc<dyn Embedder>,
    main: Option<Arc<Pack>>,
    memory: Result<Option<Arc<Pack>>>,
}

#[derive(Default)]
pub(super) struct SearchCache {
    embedder: Option<Arc<dyn Embedder>>,
    main: Option<OpenedPack>,
    memory: Option<OpenedPack>,
}

impl RhebokTools {
    pub(super) fn nothing_indexed(&self) -> bool {
        let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache
            .main
            .as_ref()
            .and_then(|held| held.pack.as_ref())
            .is_some_and(|pack| pack.rows() == 0)
    }

    pub fn pack_opens(&self) -> usize {
        self.pack_opens.load(Ordering::SeqCst)
    }

    fn opened_packs(&self) -> Result<OpenedPacks> {
        let db = Config::db_path();
        let dims = self.config.embed.dimensions;
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let embedder = match &cache.embedder {
            Some(held) => Arc::clone(held),
            None => {
                retrieval::ready_for_cli(&self.config)?;
                let fresh: Arc<dyn Embedder> =
                    Arc::from(embedding::for_config(&self.config.embed)?);
                cache.embedder = Some(Arc::clone(&fresh));
                fresh
            }
        };
        let model_id = embedder.model_id();
        let main = OpenedPack::reuse_or_open(&mut cache.main, &db, || {
            self.pack_opens.fetch_add(1, Ordering::SeqCst);
            pack::open_pack_beside(&db, &model_id, dims)
        })?;
        let memory = OpenedPack::reuse_or_open(
            &mut cache.memory,
            &memory::pack_dir(&memory::default_root()),
            || memory::open_pack(&self.config, &model_id),
        );
        Ok(OpenedPacks {
            embedder,
            main,
            memory,
        })
    }

    pub(super) fn retriever_for(
        &self,
        surface: config::Surface,
        profile: &Profile,
    ) -> Result<retrieval::RetrieverBuilder> {
        let OpenedPacks {
            embedder,
            main: pack,
            memory,
        } = self.opened_packs()?;
        Ok(retrieval::configured_from_opened(
            &self.config,
            self.config.weights_for(surface),
            profile,
            Box::new(embedder),
            pack,
            memory,
        )?
        .with_reranking(Reranking::configured(&self.config.rerank, surface)))
    }
}
