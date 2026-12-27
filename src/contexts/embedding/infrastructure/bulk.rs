use crate::contexts::embedding::local_model::model::LocalModel;
use crate::contexts::embedding::ollama::{OllamaState, PrefixScheme};
use crate::contexts::embedding::{Embedder, OllamaEmbedder};
use crate::shared::domain::config::{Config, EmbedBackend, EmbedConfig, IndexBackend};
use crate::shared::infrastructure::index_paths::IndexPaths;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChosenBackend {
    Ollama,
    Local,
}

impl ChosenBackend {
    fn spoken(self) -> &'static str {
        match self {
            ChosenBackend::Ollama => "ollama",
            ChosenBackend::Local => "the local model",
        }
    }
}

pub fn choose(backend: EmbedBackend, index: IndexBackend, ollama: &OllamaState) -> ChosenBackend {
    match backend {
        EmbedBackend::Ollama => return ChosenBackend::Ollama,
        EmbedBackend::Local => {}
    }
    match index {
        IndexBackend::Ollama => ChosenBackend::Ollama,
        IndexBackend::Local => ChosenBackend::Local,
        IndexBackend::Auto => match ollama {
            OllamaState::Reachable { missing } if missing.is_empty() => ChosenBackend::Ollama,
            _ => ChosenBackend::Local,
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirstIndex {
    KeywordFirst,
    Full,
}

pub fn first_index(chosen: ChosenBackend, index_exists: bool) -> FirstIndex {
    if chosen == ChosenBackend::Local && !index_exists {
        FirstIndex::KeywordFirst
    } else {
        FirstIndex::Full
    }
}

pub struct Announcement {
    pub chosen: ChosenBackend,
    pub reason: String,
    silent: bool,
}

impl Announcement {
    pub fn announce(&self, db: &Path) {
        if self.silent {
            return;
        }
        eprintln!(
            "rhebok: this run embeds with {} \u{2014} {}",
            self.chosen.spoken(),
            self.reason
        );
        record(db, self.chosen, &self.reason);
    }
}

pub struct Bulk {
    pub embedder: Box<dyn Embedder>,
    pub announcement: Announcement,
}

fn probe_ollama(embed: &EmbedConfig) -> OllamaState {
    crate::contexts::embedding::ollama::probe(&embed.ollama_url, std::slice::from_ref(&embed.model))
}

pub fn for_bulk(cfg: &Config) -> Result<Bulk> {
    for_bulk_at(
        cfg,
        &crate::contexts::embedding::local_model::files::model_dir(),
        probe_ollama,
    )
}

pub fn decide(cfg: &Config) -> Result<ChosenBackend> {
    decide_at(
        cfg,
        Some(&crate::contexts::embedding::local_model::files::model_dir()),
        probe_ollama,
    )
    .map(|(chosen, _)| chosen)
}

pub fn decide_before_the_model_is_needed(cfg: &Config) -> Result<ChosenBackend> {
    decide_at(cfg, None, probe_ollama).map(|(chosen, _)| chosen)
}

fn decide_at(
    cfg: &Config,
    model_dir: Option<&Path>,
    probe: impl FnOnce(&EmbedConfig) -> OllamaState,
) -> Result<(ChosenBackend, String)> {
    let embed = &cfg.embed;
    if embed.backend == EmbedBackend::Ollama {
        return Ok((ChosenBackend::Ollama, "backend = \"ollama\"".to_string()));
    }
    crate::contexts::embedding::for_config(embed)?;
    let (chosen, reason) = match embed.index_backend {
        IndexBackend::Auto => {
            let state = probe(embed);
            (
                choose(embed.backend, embed.index_backend, &state),
                auto_reason(embed, &state),
            )
        }
        forced => {
            let unasked = OllamaState::Reachable {
                missing: Vec::new(),
            };
            (
                choose(embed.backend, forced, &unasked),
                format!("index_backend = \"{}\"", forced_name(forced)),
            )
        }
    };
    let files_missing = model_dir
        .is_some_and(|dir| !crate::contexts::embedding::local_model::files::all_present(dir));
    if chosen == ChosenBackend::Local && files_missing {
        return Err(anyhow!(
            crate::contexts::embedding::local::MODEL_FILES_MISSING_NOTE
        ));
    }
    Ok((chosen, reason))
}

fn forced_name(index: IndexBackend) -> &'static str {
    match index {
        IndexBackend::Auto => "auto",
        IndexBackend::Ollama => "ollama",
        IndexBackend::Local => "local",
    }
}

fn auto_reason(embed: &EmbedConfig, state: &OllamaState) -> String {
    match state {
        OllamaState::Reachable { missing } if missing.is_empty() => {
            format!("Ollama has {}", embed.model)
        }
        OllamaState::Reachable { .. } => format!("Ollama does not have {}", embed.model),
        OllamaState::Unreachable(_) => {
            format!("Ollama is not reachable at {}", embed.ollama_url)
        }
    }
}

fn for_bulk_at(
    cfg: &Config,
    model_dir: &Path,
    probe: impl FnOnce(&EmbedConfig) -> OllamaState,
) -> Result<Bulk> {
    let (chosen, reason) = decide_at(cfg, Some(model_dir), probe)?;
    let silent = cfg.embed.backend == EmbedBackend::Ollama;
    let embedder: Box<dyn Embedder> = match chosen {
        _ if silent => crate::contexts::embedding::for_config(&cfg.embed)?,
        ChosenBackend::Ollama => Box::new(OllamaEmbedder::new(&cfg.embed)),
        ChosenBackend::Local => Box::new(InProcessEmbedder::new(&cfg.embed, model_dir)),
    };
    Ok(Bulk {
        embedder,
        announcement: Announcement {
            chosen,
            reason,
            silent,
        },
    })
}

#[derive(Serialize, Deserialize)]
struct Recorded {
    chosen: ChosenBackend,
    reason: String,
    at: u64,
}

pub struct AnnouncedOnFirstEmbed {
    inner: Box<dyn Embedder>,
    announcement: Announcement,
    db: std::path::PathBuf,
    announced: std::sync::Once,
}

impl AnnouncedOnFirstEmbed {
    pub fn new(inner: Box<dyn Embedder>, announcement: Announcement, db: &Path) -> Self {
        Self {
            inner,
            announcement,
            db: db.to_path_buf(),
            announced: std::sync::Once::new(),
        }
    }
}

impl Embedder for AnnouncedOnFirstEmbed {
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if !texts.is_empty() {
            self.announced
                .call_once(|| self.announcement.announce(&self.db));
        }
        self.inner.embed_documents(texts)
    }
    fn embed_query(&self, text: &str) -> Result<Vec<f32>> {
        self.inner.embed_query(text)
    }
    fn warm(&self) -> Result<()> {
        self.inner.warm()
    }
    fn model_id(&self) -> String {
        self.inner.model_id()
    }
    fn dimensions(&self) -> usize {
        self.inner.dimensions()
    }
}

pub fn record(db: &Path, chosen: ChosenBackend, reason: &str) {
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let recorded = Recorded {
        chosen,
        reason: reason.to_string(),
        at,
    };
    let Ok(json) = serde_json::to_string(&recorded) else {
        return;
    };
    let path = IndexPaths::of(db).indexing_backend();
    let staged = path.with_extension(format!("ibackend.{}", std::process::id()));
    let written = std::fs::write(&staged, json).and_then(|()| std::fs::rename(&staged, &path));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&staged);
        eprintln!("rhebok: could not record which backend this run embeds with \u{2014} {e}");
    }
}

pub fn last_choice(db: &Path) -> Option<(ChosenBackend, String)> {
    let text = std::fs::read_to_string(IndexPaths::of(db).indexing_backend()).ok()?;
    let recorded: Recorded = serde_json::from_str(&text).ok()?;
    Some((recorded.chosen, recorded.reason))
}

type ModelOpener = Box<dyn Fn() -> Result<Box<dyn LocalModel>> + Send + Sync>;

enum Slot {
    Unopened,
    Ready(Box<dyn LocalModel>),
    Failed(String),
}

pub struct InProcessEmbedder {
    model: String,
    dims: usize,
    slot: Mutex<Slot>,
    open: ModelOpener,
}

fn intra_threads() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    (cores / 2).max(1)
}

#[cfg(feature = "local-embed")]
fn open_ort_gemma(dir: &Path, threads: usize) -> Result<Box<dyn LocalModel>> {
    let model = crate::contexts::embedding::local_model::model::OrtGemma::open(dir, Some(threads))?;
    Ok(Box::new(model))
}

#[cfg(not(feature = "local-embed"))]
fn open_ort_gemma(_dir: &Path, _threads: usize) -> Result<Box<dyn LocalModel>> {
    Err(anyhow!(crate::contexts::embedding::NO_LOCAL_EMBED_BUILD))
}

impl InProcessEmbedder {
    pub fn new(cfg: &EmbedConfig, model_dir: &Path) -> InProcessEmbedder {
        let dir = model_dir.to_path_buf();
        let threads = intra_threads();
        InProcessEmbedder::with_opener(cfg, Box::new(move || open_ort_gemma(&dir, threads)))
    }

    pub fn with_opener(cfg: &EmbedConfig, open: ModelOpener) -> InProcessEmbedder {
        InProcessEmbedder {
            model: cfg.model.clone(),
            dims: cfg.dimensions,
            slot: Mutex::new(Slot::Unopened),
            open,
        }
    }

    fn embed(&self, prefixed: &[String]) -> Result<Vec<Vec<f32>>> {
        if prefixed.is_empty() {
            return Ok(Vec::new());
        }
        let mut slot = self
            .slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if matches!(*slot, Slot::Unopened) {
            *slot = match (self.open)() {
                Ok(model) => Slot::Ready(model),
                Err(e) => Slot::Failed(format!("{e:#}")),
            };
        }
        let model = match &mut *slot {
            Slot::Ready(model) => model,
            Slot::Failed(reason) => {
                return Err(anyhow!(
                    "the local embedding model failed to load: {reason}"
                ))
            }
            Slot::Unopened => unreachable!("the slot was filled above"),
        };
        let raw = prefixed
            .iter()
            .map(|text| model.embed_one(text))
            .collect::<Result<Vec<_>>>()?;
        crate::contexts::embedding::decode_vectors(raw, prefixed.len(), self.dims)
    }
}

impl Embedder for InProcessEmbedder {
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let prefixed: Vec<String> = texts.iter().map(|t| PrefixScheme::Gemma.doc(t)).collect();
        self.embed(&prefixed)
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>> {
        let mut vectors = self.embed(&[PrefixScheme::Gemma.query(text)])?;
        Ok(vectors.remove(0))
    }

    fn warm(&self) -> Result<()> {
        Ok(())
    }

    fn model_id(&self) -> String {
        format!("{}@{}+{}", self.model, self.dims, PrefixScheme::Gemma.tag())
    }

    fn dimensions(&self) -> usize {
        self.dims
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contexts::embedding::choice::GEMMA;
    use crate::contexts::embedding::local_model::model::NATIVE_DIMS;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    const ALL_INDEX: [IndexBackend; 3] = [
        IndexBackend::Auto,
        IndexBackend::Ollama,
        IndexBackend::Local,
    ];

    fn states() -> Vec<OllamaState> {
        vec![
            OllamaState::Unreachable("connection refused".into()),
            OllamaState::Reachable {
                missing: Vec::new(),
            },
            OllamaState::Reachable {
                missing: vec![GEMMA.model.to_string()],
            },
        ]
    }

    fn has_model() -> OllamaState {
        OllamaState::Reachable {
            missing: Vec::new(),
        }
    }

    fn local_config(index: IndexBackend) -> Config {
        let mut cfg = Config::default();
        cfg.embed.backend = EmbedBackend::Local;
        cfg.embed.index_backend = index;
        cfg.embed.model = GEMMA.model.to_string();
        cfg.embed.dimensions = GEMMA.dimensions;
        cfg
    }

    #[cfg(feature = "local-embed")]
    fn model_dir_with_files(root: &Path) -> std::path::PathBuf {
        let dir = root.join("models");
        std::fs::create_dir_all(&dir).unwrap();
        for file in crate::contexts::embedding::local_model::files::FILES {
            std::fs::write(dir.join(file.local), b"").unwrap();
        }
        dir
    }

    fn never_probed(_: &EmbedConfig) -> OllamaState {
        panic!("Ollama was probed")
    }

    fn ibackend(db: &Path) -> std::path::PathBuf {
        db.with_extension("ibackend")
    }

    #[test]
    fn an_ollama_backend_always_indexes_with_ollama() {
        for index in ALL_INDEX {
            for state in states() {
                assert_eq!(
                    choose(EmbedBackend::Ollama, index, &state),
                    ChosenBackend::Ollama,
                    "{index:?} {state:?}"
                );
            }
        }
    }

    #[test]
    fn auto_uses_ollama_only_when_it_has_the_model() {
        let auto = |state: &OllamaState| choose(EmbedBackend::Local, IndexBackend::Auto, state);
        assert_eq!(auto(&has_model()), ChosenBackend::Ollama);
        assert_eq!(
            auto(&OllamaState::Reachable {
                missing: vec![GEMMA.model.to_string()]
            }),
            ChosenBackend::Local
        );
        assert_eq!(
            auto(&OllamaState::Unreachable("connection refused".into())),
            ChosenBackend::Local
        );
    }

    #[test]
    fn forced_index_backends_win_over_auto() {
        for state in states() {
            assert_eq!(
                choose(EmbedBackend::Local, IndexBackend::Ollama, &state),
                ChosenBackend::Ollama,
                "{state:?}"
            );
            assert_eq!(
                choose(EmbedBackend::Local, IndexBackend::Local, &state),
                ChosenBackend::Local,
                "{state:?}"
            );
        }
    }

    #[test]
    fn only_a_local_first_index_goes_keyword_first() {
        assert_eq!(
            first_index(ChosenBackend::Local, false),
            FirstIndex::KeywordFirst
        );
        assert_eq!(first_index(ChosenBackend::Local, true), FirstIndex::Full);
        assert_eq!(first_index(ChosenBackend::Ollama, false), FirstIndex::Full);
        assert_eq!(first_index(ChosenBackend::Ollama, true), FirstIndex::Full);
    }

    #[test]
    fn the_choice_is_recorded_for_status() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        assert_eq!(last_choice(&db), None);
        record(&db, ChosenBackend::Local, "Ollama is not reachable");
        assert_eq!(
            last_choice(&db),
            Some((ChosenBackend::Local, "Ollama is not reachable".to_string()))
        );
        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(ibackend(&db)).unwrap()).unwrap();
        assert_eq!(json["chosen"], "local");
        assert!(json["at"].as_u64().unwrap() > 1_700_000_000, "{json}");
        record(&db, ChosenBackend::Ollama, "Ollama has the model");
        assert_eq!(last_choice(&db).unwrap().0, ChosenBackend::Ollama);
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|name| name != "db.ibackend")
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn a_corrupt_record_reads_as_no_choice() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        std::fs::write(ibackend(&db), "{\"chosen\":\"loc").unwrap();
        assert_eq!(last_choice(&db), None);
    }

    #[test]
    fn a_default_config_embeds_in_bulk_exactly_as_for_config_does() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let cfg = Config::default();
        let bulk = for_bulk_at(&cfg, &dir.path().join("models"), never_probed).unwrap();
        assert_eq!(bulk.announcement.chosen, ChosenBackend::Ollama);
        assert_eq!(
            bulk.embedder.model_id(),
            crate::contexts::embedding::for_config(&cfg.embed)
                .unwrap()
                .model_id()
        );
        bulk.announcement.announce(&db);
        assert!(!ibackend(&db).exists(), "a default config wrote .ibackend");
    }

    #[cfg(feature = "local-embed")]
    #[test]
    fn bulk_refuses_what_for_config_refuses() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = local_config(IndexBackend::Local);
        cfg.embed.model = "qwen3-embedding:0.6b".into();
        let err = for_bulk_at(&cfg, &model_dir_with_files(dir.path()), never_probed)
            .err()
            .unwrap();
        assert_eq!(
            err.to_string(),
            crate::contexts::embedding::LOCAL_GEMMA_ONLY,
            "{err:#}"
        );
    }

    #[cfg(feature = "local-embed")]
    #[test]
    fn bulk_refuses_a_prefix_scheme_that_would_stamp_another_index_even_with_ollama_up() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = local_config(IndexBackend::Auto);
        cfg.embed.prefix_scheme = Some("plain".to_string());
        let err = for_bulk_at(&cfg, &model_dir_with_files(dir.path()), |_| has_model())
            .err()
            .unwrap();
        assert_eq!(
            err.to_string(),
            crate::contexts::embedding::LOCAL_PREFIX_SCHEME,
            "{err:#}"
        );
    }

    #[cfg(feature = "local-embed")]
    #[test]
    fn a_local_choice_without_model_files_fails_with_the_install_note_and_touches_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("models");
        for (index, state) in [
            (IndexBackend::Local, has_model()),
            (
                IndexBackend::Auto,
                OllamaState::Unreachable("connection refused".into()),
            ),
        ] {
            let cfg = local_config(index);
            let err = for_bulk_at(&cfg, &missing, move |_| state).err().unwrap();
            assert_eq!(
                err.to_string(),
                crate::contexts::embedding::local::MODEL_FILES_MISSING_NOTE
            );
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[cfg(feature = "local-embed")]
    #[test]
    fn auto_probes_ollama_and_records_that_it_has_the_model_only_once_announced() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let cfg = local_config(IndexBackend::Auto);
        let probed = AtomicUsize::new(0);
        let bulk = for_bulk_at(&cfg, &dir.path().join("models"), |asked| {
            assert_eq!(asked.model, GEMMA.model);
            probed.fetch_add(1, Ordering::SeqCst);
            has_model()
        })
        .unwrap();
        assert_eq!(probed.load(Ordering::SeqCst), 1);
        let choice = &bulk.announcement;
        assert_eq!(choice.chosen, ChosenBackend::Ollama);
        assert!(choice.reason.contains(GEMMA.model), "{}", choice.reason);
        assert!(!ibackend(&db).exists(), "recorded before it was announced");
        choice.announce(&db);
        assert_eq!(
            last_choice(&db),
            Some((ChosenBackend::Ollama, choice.reason.clone()))
        );
        assert_eq!(
            bulk.embedder.model_id(),
            crate::contexts::embedding::OllamaEmbedder::new(&cfg.embed).model_id()
        );
    }

    #[cfg(feature = "local-embed")]
    #[test]
    fn a_forced_local_index_backend_never_probes_and_records_its_choice() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let cfg = local_config(IndexBackend::Local);
        let bulk = for_bulk_at(&cfg, &model_dir_with_files(dir.path()), never_probed).unwrap();
        assert_eq!(bulk.announcement.chosen, ChosenBackend::Local);
        assert!(!ibackend(&db).exists(), "recorded before it was announced");
        bulk.announcement.announce(&db);
        assert_eq!(last_choice(&db).unwrap().0, ChosenBackend::Local);
    }

    #[test]
    fn the_ollama_server_and_in_process_embedders_share_one_model_id() {
        let cfg = local_config(IndexBackend::Local).embed;
        let ollama = crate::contexts::embedding::OllamaEmbedder::new(&cfg).model_id();
        let server = crate::contexts::embedding::local::LocalEmbedder::new(&cfg).model_id();
        let in_process = InProcessEmbedder::with_opener(&cfg, failing_opener()).model_id();
        assert_eq!(ollama, server);
        assert_eq!(ollama, in_process);
        assert_eq!(ollama, format!("{}@512+gemma", GEMMA.model));
    }

    struct RecordingModel {
        seen: Arc<Mutex<Vec<String>>>,
    }

    impl LocalModel for RecordingModel {
        fn embed_one(&mut self, prefixed: &str) -> Result<Vec<f32>> {
            self.seen.lock().unwrap().push(prefixed.to_string());
            Ok((0..NATIVE_DIMS).map(|i| 1.0 + i as f32).collect())
        }
    }

    fn recording() -> (Arc<Mutex<Vec<String>>>, Arc<AtomicUsize>, ModelOpener) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let opened = Arc::new(AtomicUsize::new(0));
        let (seen2, opened2) = (seen.clone(), opened.clone());
        let open: ModelOpener = Box::new(move || {
            opened2.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(RecordingModel {
                seen: seen2.clone(),
            }) as Box<dyn LocalModel>)
        });
        (seen, opened, open)
    }

    fn failing_opener() -> ModelOpener {
        Box::new(|| anyhow::bail!("no model here"))
    }

    #[test]
    fn documents_and_queries_get_the_servers_prefixes_one_text_per_run() {
        let cfg = local_config(IndexBackend::Local).embed;
        let (seen, _, open) = recording();
        let embedder = InProcessEmbedder::with_opener(&cfg, open);
        let docs = embedder
            .embed_documents(&["alpha".to_string(), "beta".to_string()])
            .unwrap();
        let query = embedder.embed_query("gamma").unwrap();
        assert_eq!(
            *seen.lock().unwrap(),
            vec![
                "title: none | text: alpha",
                "title: none | text: beta",
                "task: search result | query: gamma",
            ]
        );
        assert_eq!(docs.len(), 2);
        for v in docs.iter().chain([&query]) {
            assert_eq!(v.len(), 512);
            let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            assert!((norm - 1.0).abs() < 1e-5, "{norm}");
        }
        let expected = crate::contexts::embedding::fit_dimensions(
            (0..NATIVE_DIMS).map(|i| 1.0 + i as f32).collect(),
            512,
        );
        assert_eq!(docs[0], expected);
        assert_eq!(embedder.dimensions(), 512);
        embedder.warm().unwrap();
    }

    #[test]
    fn the_model_is_opened_once_and_only_when_there_is_text_to_embed() {
        let cfg = local_config(IndexBackend::Local).embed;
        let (_, opened, open) = recording();
        let embedder = InProcessEmbedder::with_opener(&cfg, open);
        assert!(embedder.embed_documents(&[]).unwrap().is_empty());
        embedder.warm().unwrap();
        assert_eq!(opened.load(Ordering::SeqCst), 0);
        embedder.embed_documents(&["a".to_string()]).unwrap();
        embedder.embed_query("b").unwrap();
        assert_eq!(opened.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_model_that_failed_to_load_is_not_opened_again() {
        let cfg = local_config(IndexBackend::Local).embed;
        let opened = Arc::new(AtomicUsize::new(0));
        let counter = opened.clone();
        let embedder = InProcessEmbedder::with_opener(
            &cfg,
            Box::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
                anyhow::bail!("no model here")
            }),
        );
        for _ in 0..3 {
            let err = embedder.embed_documents(&["a".to_string()]).unwrap_err();
            assert!(format!("{err:#}").contains("no model here"), "{err:#}");
        }
        assert_eq!(opened.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_in_process_embedder_can_be_shared_by_index_workers() {
        fn shared<T: Send + Sync>() {}
        shared::<InProcessEmbedder>();
    }
}
