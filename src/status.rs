use crate::config::{Config, ModelDownloads, OcrMode, Profile, Surface};
use crate::dashboard::core::stats::Tiers;
use crate::setup::install::InstallCheck;
use crate::skip::Skip;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

#[derive(Debug, serde::Serialize)]
pub struct StatusReport {
    pub version: String,
    pub version_detail: String,
    pub install_root: String,
    pub install_checks: Vec<InstallCheck>,
    pub config_path: String,
    pub config_problems: Vec<String>,
    pub database: String,
    pub store_unavailable: Option<StoreUnavailable>,
    pub documents: i64,
    pub chunks: i64,
    pub vectors_pending: i64,
    pub memories: BTreeMap<String, usize>,
    pub memories_unavailable: Option<String>,
    pub usage: Option<Usage>,
    pub usage_unavailable: Option<String>,
    pub entities: Entities,
    pub model: Option<String>,
    pub configured_model: String,
    pub embed: Embed,
    pub tiers: Tiers,
    pub prehook: String,
    pub project: Vec<String>,
    pub sources: Vec<String>,
    pub backup: Option<Backup>,
    pub ollama: Vec<String>,
    pub ocr: Ocr,
    #[serde(flatten)]
    pub index_run: IndexRun,
    pub skipped: Vec<Skip>,
    pub skipped_ignored: usize,
    pub ocr_pending: Vec<String>,
    pub build: Option<String>,
    pub build_unreadable: Option<String>,
    pub hook_binary: HookBinary,
}

#[derive(Debug, serde::Serialize)]
#[serde(transparent)]
pub struct StoreUnavailable {
    pub error: String,
    #[serde(skip)]
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexRun {
    Idle,
    Starting,
    BackfillBetweenBatches,
    Running { progress: String },
}

impl IndexRun {
    fn read(db: &Path) -> IndexRun {
        if let Some(progress) = read_progress(&db.with_extension("progress")) {
            IndexRun::Running { progress }
        } else if crate::index::IndexLock::is_held(db) {
            IndexRun::Starting
        } else if crate::index::backfill_is_running(db) {
            IndexRun::BackfillBetweenBatches
        } else {
            IndexRun::Idle
        }
    }

    pub fn in_progress(&self) -> bool {
        *self != IndexRun::Idle
    }

    pub fn progress(&self) -> Option<&str> {
        match self {
            IndexRun::Running { progress } => Some(progress),
            _ => None,
        }
    }
}

impl serde::Serialize for IndexRun {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut fields = serializer.serialize_struct("IndexRun", 2)?;
        fields.serialize_field("indexing", &self.in_progress())?;
        fields.serialize_field("indexing_progress", &self.progress())?;
        fields.end()
    }
}

#[derive(Debug, serde::Serialize)]
pub struct Entities {
    pub enabled: bool,
    pub link: bool,
    pub matching: bool,
    pub configured: String,
    pub recorded: Option<String>,
    pub graph: EntityGraph,
    pub names: EntityNames,
    pub eligible_documents: Option<i64>,
    pub eligible_documents_error: Option<String>,
}

#[derive(Debug, serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum EntityNames {
    NotRead,
    Missing,
    Refused { reason: String },
    Usable { entities: usize },
}

impl EntityNames {
    pub fn read(db: &Path) -> EntityNames {
        let Ok(manifest) = crate::pack::manifest::Manifest::read(db) else {
            return EntityNames::NotRead;
        };
        let graph = match crate::pack::graph::Reader::open(db, manifest.rows) {
            Ok(Some(graph)) if graph.has_entity_arm() => graph,
            _ => return EntityNames::NotRead,
        };
        match crate::pack::read_entities(db, manifest.rows, &graph) {
            Ok(Some(names)) => EntityNames::Usable {
                entities: names.len(),
            },
            Ok(None) => EntityNames::Missing,
            Err(reason) => EntityNames::Refused { reason },
        }
    }
}

#[derive(Debug, serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum EntityGraph {
    NoPack,
    NoGraph,
    NoEntityArm,
    Unreadable {
        error: String,
    },
    Built {
        linkable: usize,
        chunks_with_entity: usize,
    },
}

impl EntityGraph {
    fn read(db: &Path) -> EntityGraph {
        let manifest = match crate::pack::manifest::Manifest::read(db) {
            Ok(m) => m,
            Err(_) if !db.join(crate::pack::manifest::MANIFEST_FILE).exists() => {
                return EntityGraph::NoPack
            }
            Err(e) => {
                return EntityGraph::Unreadable {
                    error: format!("{e:#}"),
                }
            }
        };
        EntityGraph::of(crate::pack::graph::Reader::open(db, manifest.rows))
    }

    fn of(opened: anyhow::Result<Option<crate::pack::graph::Reader>>) -> EntityGraph {
        match opened {
            Ok(None) => EntityGraph::NoGraph,
            Ok(Some(graph)) if !graph.has_entity_arm() => EntityGraph::NoEntityArm,
            Ok(Some(graph)) => match graph.rows_with_entity() {
                Ok(chunks_with_entity) => EntityGraph::Built {
                    linkable: graph.entity_count(),
                    chunks_with_entity,
                },
                Err(e) => EntityGraph::Unreadable {
                    error: format!("{e:#}"),
                },
            },
            Err(e) => EntityGraph::Unreadable {
                error: format!("{e:#}"),
            },
        }
    }
}

impl Entities {
    fn gather(
        cfg: &Config,
        db: &Path,
        eligible_documents: Option<i64>,
        eligible_documents_error: Option<String>,
    ) -> Entities {
        let configured = crate::entities::Extractor::from_config(cfg).configured_id();
        if !cfg.entities.enabled {
            return Entities {
                enabled: false,
                link: cfg.entities.link,
                matching: cfg.entities.match_query,
                configured,
                recorded: None,
                graph: EntityGraph::NoPack,
                names: EntityNames::NotRead,
                eligible_documents: None,
                eligible_documents_error: None,
            };
        }
        let stamp = crate::index::load_extraction_stamp(db);
        Entities {
            enabled: true,
            link: cfg.entities.link,
            matching: cfg.entities.match_query,
            configured,
            recorded: stamp.as_ref().map(|s| s.extractor.clone()),
            graph: EntityGraph::read(db),
            names: if cfg.entities.match_query {
                EntityNames::read(db)
            } else {
                EntityNames::NotRead
            },
            eligible_documents,
            eligible_documents_error,
        }
    }

    fn lines(&self) -> Vec<String> {
        if !self.enabled {
            return vec!["entities:   off".to_string()];
        }
        let extractor = self.recorded.as_deref().unwrap_or(&self.configured);
        let counts = match &self.graph {
            EntityGraph::Built {
                linkable,
                chunks_with_entity,
            } => format!("{linkable} linkable, {chunks_with_entity} chunks with a linkable entity"),
            EntityGraph::NoPack => "no index published yet".to_string(),
            EntityGraph::NoGraph | EntityGraph::NoEntityArm => {
                "no entity links in the pack".to_string()
            }
            EntityGraph::Unreadable { error } => format!("pack.graph unreadable ({error})"),
        };
        let mut lines = vec![format!("entities:   {extractor}, {counts}")];
        let indent = "            ";
        match &self.recorded {
            None => lines.push(format!(
                "{indent}no extraction is recorded for this index; run `rhebok index`"
            )),
            Some(recorded) if *recorded != self.configured => lines.push(format!(
                "{indent}the settings now say {}; the next `rhebok index` re-extracts without re-embedding",
                self.configured
            )),
            Some(_) => {}
        }
        if self.link {
            match self.graph {
                EntityGraph::NoGraph | EntityGraph::NoEntityArm => lines.push(format!(
                    "{indent}link is on but pack.graph has no entity arm, so graph expansion \
                     does not follow entities; run `rhebok index --compact`"
                )),
                _ => {}
            }
        }
        if self.matching {
            match &self.names {
                EntityNames::Usable { entities } => lines.push(format!(
                    "{indent}match is on: {entities} entities can be recognised in a question"
                )),
                EntityNames::Missing => lines.push(format!(
                    "{indent}match is on but the pack has no pack.entities, so no entity is \
                     matched; run `rhebok index --compact`"
                )),
                EntityNames::Refused { reason } => lines.push(format!(
                    "{indent}match is on but pack.entities is refused, so no entity is \
                     matched: {reason}"
                )),
                EntityNames::NotRead if matches!(self.graph, EntityGraph::NoPack) => {}
                EntityNames::NotRead => lines.push(format!(
                    "{indent}match is on but the pack has no entity links, so no entity is \
                     matched; run `rhebok index --compact`"
                )),
            }
        } else {
            lines.push(format!("{indent}match is off"));
        }
        if let Some(error) = &self.eligible_documents_error {
            lines.push(format!(
                "{indent}could not count the documents linking can use: {error}"
            ));
        }
        let minimum = crate::pack::graph::LINK_MIN_ELIGIBLE as i64;
        if let Some(eligible) = self.eligible_documents.filter(|n| *n < minimum) {
            lines.push(format!(
                "{indent}{eligible} eligible documents, and linking needs {minimum}: nothing can be linkable yet"
            ));
        }
        lines
    }
}

#[derive(Debug, serde::Serialize)]
pub struct Usage {
    pub documents_retrieved: usize,
    pub records_pending: usize,
}

#[derive(Debug, serde::Serialize)]
#[serde(tag = "backend", rename_all = "snake_case")]
pub enum Embed {
    Misconfigured {
        error: String,
    },
    Remote {
        url: String,
        model: String,
    },
    Ollama {
        url: String,
    },
    Local {
        model_dir: std::path::PathBuf,
        #[serde(serialize_with = "files_state")]
        files: Result<(), String>,
        server: Option<crate::local::protocol::Stats>,
        runtime: Option<std::path::PathBuf>,
        load_failure: Option<String>,
        socket_too_long: bool,
        last_index: Option<(crate::embed::bulk::ChosenBackend, String)>,
        index_backend: crate::config::IndexBackend,
    },
}

fn files_state<S: serde::Serializer>(
    files: &Result<(), String>,
    out: S,
) -> Result<S::Ok, S::Error> {
    match files {
        Ok(()) => out.serialize_str("ok"),
        Err(problem) => out.serialize_str(problem),
    }
}

fn idle_text(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3599 => format!("{}m", secs / 60),
        _ => format!("{}h", secs / 3600),
    }
}

pub struct LocalSnapshot {
    pub model_dir: std::path::PathBuf,
    pub files: Result<(), String>,
    pub server: Option<crate::local::protocol::Stats>,
    pub runtime: Option<std::path::PathBuf>,
    pub load_failure: Option<String>,
    pub socket_too_long: bool,
}

pub const PROCESS_NEEDS_RUNTIME: &str = crate::onnx::PROCESS_NEEDS_RUNTIME;

impl LocalSnapshot {
    pub fn read(cfg: &Config) -> LocalSnapshot {
        let model_dir = crate::local::files::model_dir();
        let files = match crate::local::files::first_problem_by_stat(&model_dir) {
            None => Ok(()),
            Some(problem) => Err(problem.to_string()),
        };
        let socket = crate::local::socket::socket_path();
        let socket_too_long = !crate::local::socket::fits(&socket);
        let server = crate::embed::local::LocalEmbedder::with_parts(
            &cfg.embed,
            socket,
            Box::new(|| Ok(None)),
        )
        .running_stats(crate::embed::local::STATS_PEEK_LIMIT);
        let load_failure = match server {
            Some(_) => None,
            None => crate::embed::local::unresolved_load_failure(),
        };
        LocalSnapshot {
            model_dir,
            files,
            server,
            runtime: crate::onnx::locate_runtime(cfg.pdf.ort_dylib_path.as_deref()),
            load_failure,
            socket_too_long,
        }
    }

    pub fn process_line(&self) -> String {
        process_line(
            &self.server,
            &self.load_failure,
            &self.files,
            &self.runtime,
            self.socket_too_long,
        )
    }
}

pub fn process_line(
    server: &Option<crate::local::protocol::Stats>,
    load_failure: &Option<String>,
    files: &Result<(), String>,
    runtime: &Option<std::path::PathBuf>,
    socket_too_long: bool,
) -> String {
    match (server, load_failure, files) {
        (Some(s), _, _) => format!(
            "process {}, {} MB, idle {}",
            s.pid,
            s.rss_bytes / (1024 * 1024),
            idle_text(s.idle_secs)
        ),
        (None, Some(reason), _) => {
            format!("the embed process failed to load the model \u{2014} {reason}")
        }
        (None, None, _) if socket_too_long => format!(
            "process cannot start \u{2014} {}",
            crate::local::socket::SOCKET_PATH_TOO_LONG
        ),
        (None, None, Err(_)) => "process not running \u{2014} it cannot start until \
             the model files are in place"
            .to_string(),
        (None, None, Ok(())) if runtime.is_none() => PROCESS_NEEDS_RUNTIME.to_string(),
        (None, None, Ok(())) => {
            "process not running \u{2014} it starts with the next prompt".to_string()
        }
    }
}

fn local_embed(cfg: &Config, db: &std::path::Path) -> Embed {
    if cfg.embed.remote.is_some() {
        return Embed::Misconfigured {
            error: crate::config::check::LOCAL_REMOTE_CONFLICT.to_string(),
        };
    }
    if !cfg!(feature = "local-embed") {
        return Embed::Misconfigured {
            error: crate::config::check::NO_LOCAL_EMBED_BUILD.to_string(),
        };
    }
    let snapshot = LocalSnapshot::read(cfg);
    Embed::Local {
        model_dir: snapshot.model_dir,
        files: snapshot.files,
        server: snapshot.server,
        runtime: snapshot.runtime,
        load_failure: snapshot.load_failure,
        socket_too_long: snapshot.socket_too_long,
        last_index: crate::embed::bulk::last_choice(db),
        index_backend: cfg.embed.index_backend,
    }
}

#[derive(Debug, serde::Serialize)]
pub struct Backup {
    pub last: String,
    pub targets: Vec<String>,
}

#[derive(Debug, serde::Serialize)]
pub struct Ocr {
    pub mode: &'static str,
    pub model_downloads: Option<&'static str>,
    pub missing_libraries: Vec<&'static str>,
    pub detail: Option<String>,
}

#[derive(Debug, serde::Serialize)]
pub struct HookBinary {
    pub path: String,
    #[serde(flatten)]
    pub verdict: HookBinaryVerdict,
}

#[derive(Debug, serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum HookBinaryVerdict {
    NotInstalled,
    Unreadable { error: String },
    OwnPathUnknown { error: String },
    OwnBytesUnreadable { error: String },
    Same,
    Mismatch { fix: String },
}

pub fn gather(cfg: &Config) -> StatusReport {
    let cfg_path = Config::config_path();
    let db = Config::db_path();
    let opened = crate::store::Store::open_existing(&db, cfg.embed.dimensions);
    // A missing index (fresh machine, `rhebok index` never run) is a
    // normal empty state — `open_existing`'s own "no index at ..."
    // error names it. Any other failure to open — most often
    // `LOAD EXTENSION vector` refusing to load — is a broken build,
    // and must say so on both stderr and in the status line itself.
    // Rendering it as "documents: 0" would read as an empty knowledge
    // base instead of a link/toolchain problem the user needs to fix.
    let store_unavailable = match &opened {
        Ok(_) => None,
        Err(e) if e.downcast_ref::<crate::store::NoIndex>().is_some() => None,
        Err(e) => {
            eprintln!("rhebok: status — the store could not be opened: {e:#}");
            Some(StoreUnavailable {
                error: format!("{e:#}"),
                summary: e
                    .downcast_ref::<crate::store::VectorExtensionMissing>()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| "could not open (see stderr)".to_string()),
            })
        }
    };
    let eligible_count = opened
        .as_ref()
        .ok()
        .filter(|_| cfg.entities.enabled)
        .map(|s| s.count_eligible_documents());
    let (eligible_documents, eligible_documents_error) = match eligible_count {
        Some(Ok(n)) => (Some(n), None),
        Some(Err(e)) => (None, Some(format!("{e:#}"))),
        None => (None, None),
    };
    let snap = opened
        .map(|s| s.status_snapshot())
        .unwrap_or(crate::store::StatusSnapshot {
            documents: 0,
            chunks: 0,
            model: None,
            skipped: Vec::new(),
            ocr_pending: Vec::new(),
            vectors_pending: 0,
        });
    let (skipped, skipped_ignored) = crate::skip::split_ignored(snap.skipped, &cfg.ignore);
    let paths = crate::setup::Paths::from_env();
    let installed = env!("CARGO_PKG_VERSION");
    let version_detail = crate::update::version_line(
        installed,
        crate::update::UpdateCheck::read(&paths.update_json).as_ref(),
        crate::update::Status::running(&paths.update_status).as_ref(),
        crate::update::now(),
    );
    let install_checks = crate::setup::install::install_checks(
        &paths,
        &crate::setup::claude::ClaudeCli::from_env(),
        installed,
        &std::env::current_exe().unwrap_or_default(),
    );
    let config_problems = crate::config::edit::read_document(&cfg_path)
        .ok()
        .flatten()
        .map(|text| crate::config::check::check(&text))
        .unwrap_or_default()
        .iter()
        .map(ToString::to_string)
        .collect();
    let (memories, memories_unavailable) =
        match crate::memory::counts_at(&crate::memory::default_root()) {
            Ok(counts) => (
                counts
                    .into_iter()
                    .map(|(kind, n)| (kind.as_str().to_string(), n))
                    .collect(),
                None,
            ),
            Err(e) => {
                eprintln!("rhebok: status — the memory store could not be read: {e:#}");
                (BTreeMap::new(), Some(format!("{e:#}")))
            }
        };
    let (usage, usage_unavailable) = match crate::usage::load(&db) {
        Ok(map) => (
            Some(Usage {
                documents_retrieved: map.len(),
                records_pending: crate::usage::pending(&db),
            }),
            None,
        ),
        Err(e) => (None, Some(format!("{e:#}"))),
    };
    let embed = match (&cfg.embed.remote, &cfg.embed.remote_error) {
        (_, Some(e)) => Embed::Misconfigured { error: e.clone() },
        _ if cfg.embed.backend == crate::config::EmbedBackend::Local => local_embed(cfg, &db),
        (Some(r), None) => Embed::Remote {
            url: r.url.clone(),
            model: r.model.clone(),
        },
        (None, None) => Embed::Ollama {
            url: cfg.embed.ollama_url.clone(),
        },
    };
    let project = std::env::current_dir()
        .map(|here| {
            crate::project::describe(&crate::project::resolve(cfg, &here), &here)
                .lines()
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let index_run = IndexRun::read(&db);
    let own_exe = std::env::current_exe().map_err(|e| e.to_string());
    let own_hash = own_exe
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|p| crate::sha256::hex_of_file(p).map_err(|e| e.to_string()));
    let hook_binary = HookBinary {
        path: paths.bin.display().to_string(),
        verdict: hook_binary_verdict(&paths.bin, &own_exe, &own_hash),
    };
    StatusReport {
        version: installed.to_string(),
        version_detail,
        install_root: paths.root.display().to_string(),
        install_checks,
        config_path: cfg_path.display().to_string(),
        config_problems,
        database: db.display().to_string(),
        store_unavailable,
        documents: snap.documents,
        chunks: snap.chunks,
        vectors_pending: snap.vectors_pending,
        memories,
        memories_unavailable,
        usage,
        usage_unavailable,
        entities: Entities::gather(cfg, &db, eligible_documents, eligible_documents_error),
        model: snap.model,
        configured_model: cfg.embed.model.clone(),
        embed,
        tiers: Tiers {
            hook: cfg.quality_for(Surface::Hook),
            mcp: cfg.quality_for(Surface::Mcp),
        },
        prehook: cfg.prehook.injector.describe().to_string(),
        project,
        sources: cfg
            .sources
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        backup: backup(cfg, &db),
        ollama: crate::setup::ollama::status_lines(
            &cfg.embed.ollama_url,
            &crate::setup::ollama::ollama_models(cfg),
        ),
        ocr: ocr(cfg),
        index_run,
        skipped,
        skipped_ignored,
        ocr_pending: snap.ocr_pending,
        build: own_hash.as_ref().ok().cloned(),
        build_unreadable: own_hash.as_ref().err().cloned(),
        hook_binary,
    }
}

#[cfg(feature = "backup")]
fn backup(cfg: &Config, db: &Path) -> Option<Backup> {
    crate::backup::is_configured(cfg).then(|| Backup {
        last: crate::backup::describe_age(crate::backup::read_stamp(db)),
        targets: cfg.backup.targets.clone(),
    })
}

#[cfg(not(feature = "backup"))]
fn backup(_cfg: &Config, _db: &Path) -> Option<Backup> {
    None
}

// Scanned PDFs are read only if two external libraries are present,
// and neither is discoverable by default on macOS. Reporting them
// here is the difference between "OCR is on" and OCR actually
// having a chance to run. Location only — a library that is found
// can still fail to load, so this never claims OCR works.
fn ocr(cfg: &Config) -> Ocr {
    let mode = match cfg.pdf.ocr {
        OcrMode::Off => {
            return Ocr {
                mode: "off",
                model_downloads: None,
                missing_libraries: Vec::new(),
                detail: None,
            }
        }
        OcrMode::Force => "force",
        _ => "auto",
    };
    let missing: Vec<&'static str> = crate::loaders::pdf::ocr_library_paths(&cfg.pdf)
        .into_iter()
        .filter(|(_, path)| path.is_none())
        .map(|(name, _)| name)
        .collect();
    Ocr {
        mode,
        // Reported beside the library paths for the same reason
        // they are: an offline install that silently tried the
        // network, or a locked-down one that silently did not,
        // both look like "OCR did nothing".
        //
        // UNCONDITIONAL, symmetric with the `ocr:` line below.
        // Printing only the offline case meant a user who had
        // explicitly set `if-missing` saw exactly what a user who
        // had set nothing saw, so the setting could not be
        // confirmed to have taken effect from the tool's own
        // output — which is the shape of thing this project's
        // failure culture exists to refuse.
        model_downloads: Some(match cfg.pdf.model_downloads {
            ModelDownloads::Offline => "offline (never downloaded)",
            ModelDownloads::IfMissing => "if-missing (downloaded on first use)",
        }),
        detail: Some(crate::loaders::pdf::describe_ocr(mode, &cfg.pdf, &missing)),
        missing_libraries: missing,
    }
}

fn hook_binary_verdict(
    bin: &Path,
    own_exe: &Result<PathBuf, String>,
    own_hash: &Result<String, String>,
) -> HookBinaryVerdict {
    match std::fs::metadata(bin) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return HookBinaryVerdict::NotInstalled
        }
        Err(e) => {
            return HookBinaryVerdict::Unreadable {
                error: e.to_string(),
            }
        }
        Ok(_) => {}
    }
    let theirs = match crate::sha256::hex_of_file(bin) {
        Ok(h) => h,
        Err(e) => {
            return HookBinaryVerdict::Unreadable {
                error: e.to_string(),
            }
        }
    };
    let mine_path = match own_exe {
        Ok(p) => p,
        Err(error) => {
            return HookBinaryVerdict::OwnPathUnknown {
                error: error.clone(),
            }
        }
    };
    match own_hash {
        Err(error) => HookBinaryVerdict::OwnBytesUnreadable {
            error: error.clone(),
        },
        Ok(mine) if *mine == theirs => HookBinaryVerdict::Same,
        Ok(_) => HookBinaryVerdict::Mismatch {
            fix: format!(
                "rm -f {} && cp {} {}",
                bin.display(),
                mine_path.display(),
                bin.display()
            ),
        },
    }
}

/// Render the progress file written by a running index, if one is active.
///
/// Returns `None` when no run is in progress, and also when the file is stale:
/// a killed indexer cannot clean up after itself, so a progress file whose
/// process is gone must not be reported as live work.
fn read_progress(path: &std::path::Path) -> Option<String> {
    let raw = std::fs::read_to_string(path).ok()?;
    let num = |k: &str| -> f64 {
        raw.split(&format!("\"{k}\":"))
            .nth(1)
            .and_then(|s| {
                s.split(|c: char| !c.is_ascii_digit() && c != '.' && c != '-')
                    .find(|t| !t.is_empty())
            })
            .and_then(|t| t.parse().ok())
            .unwrap_or(0.0)
    };
    let pid = num("pid") as u32;
    if pid != 0 && !crate::index::pid_is_alive(pid) {
        let _ = std::fs::remove_file(path);
        return None;
    }
    let mins = |s: f64| format!("{}m{:02}s", (s as u64) / 60, (s as u64) % 60);
    let phase = if raw.contains(r#""phase":"ocr_recognize""#) {
        "OCR pass, recognizing scanned PDFs: "
    } else if raw.contains(r#""phase":"ocr_index""#) {
        "OCR pass, indexing recognized text: "
    } else {
        ""
    };
    Some(format!(
        "{phase}{:.1}%  {}/{} docs  {} chunks  {} elapsed  {} left",
        num("pct"),
        num("docs_done") as u64,
        num("docs_total") as u64,
        num("chunks") as u64,
        mins(num("elapsed_s")),
        mins(num("eta_s")),
    ))
}

impl StatusReport {
    pub fn text(&self) -> String {
        let mut out = String::new();
        self.write_text(&mut out)
            .expect("writing to a String cannot fail");
        out
    }

    fn write_text(&self, out: &mut String) -> std::fmt::Result {
        writeln!(out, "version:    {}", self.version_detail)?;
        let failed: Vec<_> = self.install_checks.iter().filter(|c| !c.ok).collect();
        if failed.is_empty() {
            writeln!(out, "install:    {}  ok", self.install_root)?;
        } else {
            writeln!(
                out,
                "install:    {}  {} problem(s) — run rhebok install",
                self.install_root,
                failed.len()
            )?;
            for c in failed {
                writeln!(out, "  - {}: {}", c.name, c.detail)?;
            }
        }
        writeln!(out, "config:     {}", self.config_path)?;
        if !self.config_problems.is_empty() {
            writeln!(
                out,
                "            {} problem(s) — run rhebok config check; the hook ignores what it cannot read",
                self.config_problems.len()
            )?;
            for e in &self.config_problems {
                writeln!(out, "  - {e}")?;
            }
        }
        writeln!(out, "database:   {}", self.database)?;
        if let Some(why) = &self.store_unavailable {
            writeln!(
                out,
                "store:      UNAVAILABLE — {}; counts below are not meaningful",
                why.summary
            )?;
        }
        writeln!(out, "documents:  {}", self.documents)?;
        if self.memories_unavailable.is_some() {
            writeln!(
                out,
                "memory:     UNAVAILABLE — could not read the memory store (see stderr)"
            )?;
        } else {
            let mut kinds: Vec<String> = self
                .memories
                .iter()
                .map(|(k, n)| format!("{n} {k}{}", if *n == 1 { "" } else { "s" }))
                .collect();
            kinds.sort();
            if kinds.is_empty() {
                writeln!(out, "memory:     none")?;
            } else {
                writeln!(out, "memory:     {}", kinds.join(", "))?;
            }
        }
        // A half-embedded index that presents as complete is a worse
        // outcome than the slow synchronous index this task replaces, so
        // the backlog is always named explicitly rather than folded
        // silently into the chunk count.
        if self.vectors_pending > 0 {
            writeln!(
                out,
                "chunks:     {} ({} vectors pending — run `rhebok index --backfill`)",
                self.chunks, self.vectors_pending
            )?;
        } else {
            writeln!(out, "chunks:     {}", self.chunks)?;
        }
        match (&self.usage, &self.usage_unavailable) {
            (_, Some(e)) => writeln!(out, "usage:      UNAVAILABLE — {e}")?,
            (Some(u), None) => writeln!(
                out,
                "usage:      {} documents retrieved, {} records waiting for the next index",
                u.documents_retrieved, u.records_pending
            )?,
            (None, None) => {}
        }
        for line in self.entities.lines() {
            writeln!(out, "{line}")?;
        }
        writeln!(
            out,
            "model:      {} (configured: {})",
            self.model.as_deref().unwrap_or("-"),
            self.configured_model
        )?;
        match &self.embed {
            Embed::Misconfigured { error } => writeln!(out, "embed:      MISCONFIGURED — {error}")?,
            Embed::Remote { url, model } => {
                writeln!(out, "embed:      {url} (model {model}; ollama bypassed)")?
            }
            Embed::Ollama { url } => writeln!(out, "embed:      {url} (ollama)")?,
            Embed::Local {
                files,
                server,
                runtime,
                load_failure,
                socket_too_long,
                last_index,
                index_backend,
                ..
            } => {
                let process = process_line(server, load_failure, files, runtime, *socket_too_long);
                writeln!(out, "embed:      local (embeddinggemma-2, {process})")?;
                match files {
                    Ok(()) => writeln!(out, "            model files: ok")?,
                    Err(problem) => writeln!(out, "            model files: {problem}")?,
                }
                match runtime {
                    Some(path) => writeln!(out, "            onnx runtime: {}", path.display())?,
                    None => writeln!(
                        out,
                        "            onnx runtime: not found \u{2014} {}",
                        crate::onnx::RUNTIME_INSTALL
                    )?,
                }
                let mode = match index_backend {
                    crate::config::IndexBackend::Auto => "auto",
                    crate::config::IndexBackend::Ollama => "ollama",
                    crate::config::IndexBackend::Local => "local",
                };
                match last_index {
                    Some((chosen, reason)) => {
                        let name = match chosen {
                            crate::embed::bulk::ChosenBackend::Ollama => "ollama",
                            crate::embed::bulk::ChosenBackend::Local => "local",
                        };
                        if *index_backend == crate::config::IndexBackend::Auto {
                            writeln!(out, "indexing:   {name} (auto: {reason})")?
                        } else {
                            writeln!(out, "indexing:   {name} ({reason})")?
                        }
                    }
                    None => writeln!(out, "indexing:   decided at the next index ({mode})")?,
                }
            }
        }
        writeln!(
            out,
            "hook:       tier {} ({})",
            self.tiers.hook,
            Profile::tier(self.tiers.hook).name
        )?;
        writeln!(out, "prehook:    {}", self.prehook)?;
        for line in &self.project {
            writeln!(out, "project:    {line}")?;
        }
        writeln!(
            out,
            "mcp:        tier {} ({})",
            self.tiers.mcp,
            Profile::tier(self.tiers.mcp).name
        )?;
        writeln!(out, "sources:    {}", self.sources.len())?;
        if let Some(b) = &self.backup {
            writeln!(out, "backup:     {} ({})", b.last, b.targets.join(", "))?;
        }

        for line in &self.ollama {
            writeln!(out, "ollama:     {line}")?;
        }

        match (self.ocr.model_downloads, &self.ocr.detail) {
            (Some(models), Some(detail)) => {
                writeln!(out, "ocr models: {models}")?;
                writeln!(out, "ocr:        {detail}")?;
            }
            _ => writeln!(out, "ocr:        off")?,
        }

        // A run in progress. The SessionStart indexer is detached and its
        // stderr goes to a log file, so without this there is no way to ask
        // how far a background index has got — or whether one is running.
        match &self.index_run {
            IndexRun::Running { progress } => writeln!(out, "indexing:   {progress}")?,
            IndexRun::Starting => writeln!(out, "indexing:   starting…")?,
            IndexRun::BackfillBetweenBatches => {
                writeln!(out, "indexing:   backfill running, between batches")?
            }
            IndexRun::Idle => {}
        }
        // The last run's skips. Without this the only report was an
        // `eprintln!` from a process whose stderr goes to a log nobody
        // opens, so a scanned PDF vanished from search with no explanation.
        if self.skipped.is_empty() && self.skipped_ignored == 0 {
            writeln!(out, "skipped:    none")?;
        } else if self.skipped.is_empty() {
            writeln!(
                out,
                "skipped:    none shown, {} matched by `ignore`",
                self.skipped_ignored
            )?;
        } else {
            writeln!(out, "skipped:    {} (not indexed)", self.skipped.len())?;
            for line in self.skipped.iter().take(10) {
                writeln!(out, "  - {line}")?;
            }
            if self.skipped.len() > 10 {
                writeln!(out, "  … and {} more", self.skipped.len() - 10)?;
            }
        }
        if !self.ocr_pending.is_empty() {
            writeln!(
                out,
                "ocr queue:  {} PDF(s) waiting for the OCR pass",
                self.ocr_pending.len()
            )?;
        }

        match (&self.build, &self.build_unreadable) {
            (Some(h), _) => writeln!(out, "build:      {h}")?,
            (None, e) => writeln!(
                out,
                "build:      unknown (could not read this binary's own bytes: {})",
                e.as_deref().unwrap_or_default()
            )?,
        }
        let bin = &self.hook_binary.path;
        match &self.hook_binary.verdict {
            HookBinaryVerdict::NotInstalled => writeln!(
                out,
                "hook binary:{bin} — not installed yet (run `rhebok install`)"
            )?,
            HookBinaryVerdict::Unreadable { error } => {
                writeln!(out, "hook binary:{bin} — could not read ({error})")?
            }
            HookBinaryVerdict::OwnPathUnknown { error } => writeln!(
                out,
                "hook binary:{bin} — could not determine this binary's own path to compare ({error})"
            )?,
            HookBinaryVerdict::OwnBytesUnreadable { error } => writeln!(
                out,
                "hook binary:{bin} — could not read this binary's own bytes to compare ({error})"
            )?,
            HookBinaryVerdict::Same => writeln!(out, "hook binary:{bin} — same as this binary")?,
            HookBinaryVerdict::Mismatch { fix } => {
                writeln!(
                    out,
                    "hook binary:{bin} — MISMATCH — the hook runs a different build"
                )?;
                writeln!(out, "            fix: {fix}")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{read_progress, Entities, EntityGraph, EntityNames};
    use crate::config::Config;
    use crate::pack::graph::{self, Source};

    fn built_graph(dir: &std::path::Path) -> EntityGraph {
        let mut ids = Vec::new();
        let mut chunks = Vec::new();
        for d in 0..42 {
            let id = format!("doc{d:02}:0");
            ids.push(id.clone());
            chunks.push((id, format!("doc{d:02}"), 0));
        }
        let documents: Vec<String> = chunks.iter().map(|(_, doc, _)| doc.clone()).collect();
        let mentions = ["doc00:0", "doc01:0"]
            .map(|id| {
                (
                    id.to_string(),
                    "Grace Hopper".to_string(),
                    "person".to_string(),
                )
            })
            .to_vec();
        let source = Source {
            chunks,
            documents: documents.clone(),
            eligible_documents: documents,
            mentions,
            ..Default::default()
        };
        graph::write(dir, &ids, &source).unwrap();
        EntityGraph::of(graph::Reader::open(dir, ids.len()))
    }

    fn enabled(graph: EntityGraph) -> Entities {
        Entities {
            enabled: true,
            link: false,
            matching: false,
            configured: "patterns/1".to_string(),
            recorded: Some("patterns/1".to_string()),
            graph,
            names: EntityNames::NotRead,
            eligible_documents: Some(500),
            eligible_documents_error: None,
        }
    }

    #[test]
    fn status_reports_entities() {
        let dir = tempfile::tempdir().unwrap();
        let off = Entities::gather(&Config::default(), &dir.path().join("db"), Some(500), None);
        assert_eq!(off.lines(), vec!["entities:   off"]);

        let db = dir.path().join("db");
        std::fs::write(
            crate::index::extraction_stamp_path(&db),
            r#"{"extractor":"patterns/1"}"#,
        )
        .unwrap();
        let mut cfg = Config::default();
        cfg.entities.enabled = true;
        let read = Entities::gather(&cfg, &db, Some(500), None);
        assert_eq!(read.recorded.as_deref(), Some("patterns/1"));

        let built = enabled(built_graph(dir.path()));
        assert_eq!(
            built.lines(),
            vec![
                "entities:   patterns/1, 1 linkable, 2 chunks with a linkable entity",
                "            match is off"
            ]
        );

        let mut matching = enabled(built_graph(dir.path()));
        matching.matching = true;
        matching.names = EntityNames::Usable { entities: 1 };
        assert!(matching
            .lines()
            .join("\n")
            .contains("match is on: 1 entities can be recognised"));
        matching.names = EntityNames::Missing;
        assert!(matching.lines().join("\n").contains("no pack.entities"));
        assert!(matching
            .lines()
            .join("\n")
            .contains("rhebok index --compact"));
        matching.names = EntityNames::Refused {
            reason: "different generations".to_string(),
        };
        assert!(matching
            .lines()
            .join("\n")
            .contains("pack.entities is refused"));
        matching.names = EntityNames::NotRead;
        matching.graph = EntityGraph::NoEntityArm;
        assert!(matching.lines().join("\n").contains("no entity links"));
    }

    #[test]
    fn status_says_why_entities_are_not_linking() {
        let mut v1 = enabled(EntityGraph::NoEntityArm);
        v1.link = true;
        assert!(v1.lines().join("\n").contains("rhebok index --compact"));

        let mut quiet = enabled(EntityGraph::NoEntityArm);
        quiet.link = false;
        assert!(!quiet.lines().join("\n").contains("--compact"));

        let mut small = enabled(EntityGraph::NoPack);
        small.eligible_documents = Some(39);
        assert!(small
            .lines()
            .join("\n")
            .contains("nothing can be linkable yet"));
        small.eligible_documents = Some(40);
        assert!(!small
            .lines()
            .join("\n")
            .contains("nothing can be linkable yet"));

        let mut failed = enabled(EntityGraph::NoPack);
        failed.eligible_documents = None;
        failed.eligible_documents_error = Some("store is busy".to_string());
        assert!(failed
            .lines()
            .join("\n")
            .contains("could not count the documents linking can use: store is busy"));

        let mut stale = enabled(EntityGraph::NoPack);
        stale.recorded = None;
        assert!(stale.lines().join("\n").contains("run `rhebok index`"));
        stale.recorded = Some("patterns/0".to_string());
        assert!(stale
            .lines()
            .join("\n")
            .contains("re-extracts without re-embedding"));
    }

    fn line(phase: &str) -> String {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.progress");
        let raw = format!(
            r#"{{"phase":"{phase}","pct":50.0,"docs_done":2,"docs_total":4,"chunks":0,"bytes_done":0,"bytes_total":0,"elapsed_s":60,"eta_s":60,"pid":{}}}"#,
            std::process::id()
        );
        std::fs::write(&path, raw).unwrap();
        read_progress(&path).unwrap()
    }

    #[test]
    fn the_indexing_line_names_the_ocr_pass() {
        assert!(line("ocr_recognize")
            .starts_with("OCR pass, recognizing scanned PDFs: 50.0%  2/4 docs"));
        assert!(line("ocr_index").starts_with("OCR pass, indexing recognized text: 50.0%"));
        assert!(line("index").starts_with("50.0%  2/4 docs"));
    }
}
