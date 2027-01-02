use crate::contexts::agents::InstallCheck;
use crate::contexts::corpus::{self, entities};
use crate::contexts::diagnostics::infrastructure::gather_status::read_progress;
use crate::contexts::diagnostics::stats::Tiers;
use crate::contexts::embedding::local::process_line;
use crate::contexts::embedding::local_model::protocol;
use crate::contexts::embedding::{bulk, onnx};
use crate::shared::domain::config::{self, Config, Profile};
use crate::shared::domain::skip::Skip;
use crate::shared::infrastructure::index_lock::backfill_is_running;
use crate::shared::infrastructure::index_lock::IndexLock;
use crate::shared::infrastructure::index_paths::IndexPaths;
use crate::shared::infrastructure::pack;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reranker: Option<String>,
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
    pub(crate) fn read(db: &Path) -> IndexRun {
        if let Some(progress) = read_progress(&IndexPaths::of(db).progress()) {
            IndexRun::Running { progress }
        } else if IndexLock::is_held(db) {
            IndexRun::Starting
        } else if backfill_is_running(db) {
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
        let Ok(manifest) = pack::manifest::Manifest::read(db) else {
            return EntityNames::NotRead;
        };
        let graph = match pack::graph::Reader::open(db, manifest.rows) {
            Ok(Some(graph)) if graph.has_entity_arm() => graph,
            _ => return EntityNames::NotRead,
        };
        match pack::read_entities(db, manifest.rows, &graph) {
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
        let manifest = match pack::manifest::Manifest::read(db) {
            Ok(m) => m,
            Err(_) if !db.join(pack::manifest::MANIFEST_FILE).exists() => {
                return EntityGraph::NoPack
            }
            Err(e) => {
                return EntityGraph::Unreadable {
                    error: format!("{e:#}"),
                }
            }
        };
        EntityGraph::of(pack::graph::Reader::open(db, manifest.rows))
    }

    fn of(opened: anyhow::Result<Option<pack::graph::Reader>>) -> EntityGraph {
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
    pub(crate) fn gather(
        cfg: &Config,
        db: &Path,
        eligible_documents: Option<i64>,
        eligible_documents_error: Option<String>,
    ) -> Entities {
        let configured = entities::Extractor::from_config(cfg).configured_id();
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
        let stamp = corpus::load_extraction_stamp(db);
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
        let minimum = pack::graph::LINK_MIN_ELIGIBLE as i64;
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
        server: Option<protocol::Stats>,
        runtime: Option<std::path::PathBuf>,
        load_failure: Option<String>,
        socket_too_long: bool,
        last_index: Option<(bulk::ChosenBackend, String)>,
        index_backend: config::IndexBackend,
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
                        onnx::RUNTIME_INSTALL
                    )?,
                }
                let mode = match index_backend {
                    config::IndexBackend::Auto => "auto",
                    config::IndexBackend::Ollama => "ollama",
                    config::IndexBackend::Local => "local",
                };
                match last_index {
                    Some((chosen, reason)) => {
                        let name = match chosen {
                            bulk::ChosenBackend::Ollama => "ollama",
                            bulk::ChosenBackend::Local => "local",
                        };
                        if *index_backend == config::IndexBackend::Auto {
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
        if let Some(line) = &self.reranker {
            writeln!(out, "reranker:   {line}")?;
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
    use super::*;
    use crate::shared::domain::config::Config;
    use crate::shared::infrastructure::pack::graph::{self, Source};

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
            crate::contexts::corpus::extraction_stamp_path(&db),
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
}
