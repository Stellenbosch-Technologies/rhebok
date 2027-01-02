use crate::contexts::diagnostics::infrastructure::status_report::{
    Backup, Embed, Entities, HookBinary, HookBinaryVerdict, IndexRun, Ocr, StatusReport,
    StoreUnavailable, Usage,
};
use crate::contexts::diagnostics::stats::Tiers;
use crate::contexts::embedding::local::LocalSnapshot;
use crate::shared::domain::config::{Config, ModelDownloads, OcrMode, Surface};
use crate::shared::infrastructure::store::{self, IndexReader};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn local_embed(cfg: &Config, db: &std::path::Path) -> Embed {
    if cfg.embed.remote.is_some() {
        return Embed::Misconfigured {
            error: crate::contexts::embedding::LOCAL_REMOTE_CONFLICT.to_string(),
        };
    }
    if !cfg!(feature = "local-embed") {
        return Embed::Misconfigured {
            error: crate::contexts::embedding::NO_LOCAL_EMBED_BUILD.to_string(),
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
        last_index: crate::contexts::embedding::bulk::last_choice(db),
        index_backend: cfg.embed.index_backend,
    }
}

pub fn gather(cfg: &Config) -> StatusReport {
    let cfg_path = Config::config_path();
    let db = Config::db_path();
    let opened = IndexReader::open(&db, cfg.embed.dimensions);
    // A missing index (fresh machine, `rhebok index` never run) is a
    // normal empty state — `IndexReader::open`'s own "no index at ..."
    // error names it. Any other failure to open must say so on both
    // stderr and in the status line itself. Rendering it as
    // "documents: 0" would read as an empty knowledge base.
    let store_unavailable = match &opened {
        Ok(_) => None,
        Err(e) if e.downcast_ref::<store::NoIndex>().is_some() => None,
        Err(e) => {
            eprintln!("rhebok: status — the store could not be opened: {e:#}");
            Some(StoreUnavailable {
                error: format!("{e:#}"),
                summary: "could not open (see stderr)".to_string(),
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
        .unwrap_or(store::StatusSnapshot {
            documents: 0,
            chunks: 0,
            model: None,
            skipped: Vec::new(),
            ocr_pending: Vec::new(),
            vectors_pending: 0,
        });
    let (skipped, skipped_ignored) =
        crate::shared::domain::skip::split_ignored(snap.skipped, &cfg.ignore);
    let paths = crate::shared::infrastructure::install_paths::Paths::from_env();
    let installed = env!("CARGO_PKG_VERSION");
    let version_detail = crate::contexts::installation::update::version_line(
        installed,
        crate::contexts::installation::update::UpdateCheck::read(&paths.update_json).as_ref(),
        crate::contexts::installation::update::Status::running(&paths.update_status).as_ref(),
        crate::contexts::installation::update::now(),
    );
    let install_checks = crate::contexts::agents::install_checks(
        &paths,
        &crate::contexts::agents::claude::ClaudeCli::from_env(),
        installed,
        &std::env::current_exe().unwrap_or_default(),
    );
    let config_problems = crate::contexts::settings::edit::read_document(&cfg_path)
        .ok()
        .flatten()
        .map(|text| crate::contexts::settings::check::check(&text))
        .unwrap_or_default()
        .iter()
        .map(ToString::to_string)
        .collect();
    let (memories, memories_unavailable) = match crate::contexts::memory::CountMemoriesHandler::new(
        &crate::contexts::memory::MemoryReader::at_default_root(),
    )
    .handle()
    {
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
    let (usage, usage_unavailable) = match crate::contexts::corpus::usage::load(&db) {
        Ok(map) => (
            Some(Usage {
                documents_retrieved: map.len(),
                records_pending: crate::contexts::corpus::usage::pending(&db),
            }),
            None,
        ),
        Err(e) => (None, Some(format!("{e:#}"))),
    };
    let embed = match (&cfg.embed.remote, &cfg.embed.remote_error) {
        (_, Some(e)) => Embed::Misconfigured { error: e.clone() },
        _ if cfg.embed.backend == crate::shared::domain::config::EmbedBackend::Local => {
            local_embed(cfg, &db)
        }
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
            crate::contexts::projects::describe(
                &crate::contexts::projects::resolve(cfg, &here),
                &here,
            )
            .lines()
            .map(str::to_string)
            .collect()
        })
        .unwrap_or_default();
    let index_run = IndexRun::read(&db);
    let own_exe = std::env::current_exe().map_err(|e| e.to_string());
    let own_hash = own_exe.as_ref().map_err(Clone::clone).and_then(|p| {
        crate::shared::infrastructure::sha256::hex_of_file(p).map_err(|e| e.to_string())
    });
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
        ollama: crate::contexts::installation::ollama::status_lines(
            &cfg.embed.ollama_url,
            &crate::contexts::installation::ollama::ollama_models(cfg),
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
pub(crate) fn backup(cfg: &Config, db: &Path) -> Option<Backup> {
    crate::contexts::backup::is_configured(cfg).then(|| Backup {
        last: crate::contexts::backup::describe_age(crate::contexts::backup::read_stamp(db)),
        targets: cfg.backup.targets.clone(),
    })
}

#[cfg(not(feature = "backup"))]
pub(crate) fn backup(_cfg: &Config, _db: &Path) -> Option<Backup> {
    None
}

// Scanned PDFs are read only if two external libraries are present,
// and neither is discoverable by default on macOS. Reporting them
// here is the difference between "OCR is on" and OCR actually
// having a chance to run. Location only — a library that is found
// can still fail to load, so this never claims OCR works.
pub(crate) fn ocr(cfg: &Config) -> Ocr {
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
    let missing: Vec<&'static str> =
        crate::contexts::corpus::loaders::pdf::ocr_library_paths(&cfg.pdf)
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
        detail: Some(crate::contexts::corpus::loaders::pdf::describe_ocr(
            mode, &cfg.pdf, &missing,
        )),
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
    let theirs = match crate::shared::infrastructure::sha256::hex_of_file(bin) {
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
pub(crate) fn read_progress(path: &std::path::Path) -> Option<String> {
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
    if pid != 0 && !crate::shared::infrastructure::processes::pid_is_alive(pid) {
        let _ = std::fs::remove_file(path);
        return None;
    }
    if crate::shared::infrastructure::processes::belongs_to_another_program(pid) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn line(phase: &str) -> String {
        line_of(phase, std::process::id()).unwrap()
    }

    fn line_of(phase: &str, pid: u32) -> Option<String> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.progress");
        let raw = format!(
            r#"{{"phase":"{phase}","pct":50.0,"docs_done":2,"docs_total":4,"chunks":0,"bytes_done":0,"bytes_total":0,"elapsed_s":60,"eta_s":60,"pid":{pid}}}"#
        );
        std::fs::write(&path, raw).unwrap();
        read_progress(&path)
    }

    #[cfg(unix)]
    #[test]
    fn a_number_that_the_system_took_over_is_no_index_run() {
        assert_eq!(line_of("index", 1), None);
    }

    #[test]
    fn the_indexing_line_names_the_ocr_pass() {
        assert!(line("ocr_recognize")
            .starts_with("OCR pass, recognizing scanned PDFs: 50.0%  2/4 docs"));
        assert!(line("ocr_index").starts_with("OCR pass, indexing recognized text: 50.0%"));
        assert!(line("index").starts_with("50.0%  2/4 docs"));
    }
}
