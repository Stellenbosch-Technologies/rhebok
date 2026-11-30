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
pub struct Usage {
    pub documents_retrieved: usize,
    pub records_pending: usize,
}

#[derive(Debug, serde::Serialize)]
#[serde(tag = "backend", rename_all = "snake_case")]
pub enum Embed {
    Misconfigured { error: String },
    Remote { url: String, model: String },
    Ollama { url: String },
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
    use super::read_progress;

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
