use crate::contexts::backup;
use crate::shared::domain::config::Config;
use anyhow::Result;

#[derive(clap::Args)]
pub struct RestoreArgs {
    /// A generation key, e.g. `manifest/2026-08-25T03-00-00.000Z.json`; defaults to the newest
    #[arg(long)]
    generation: Option<String>,
    /// Also restore the index; refused if it was built with a different model, width, or chunk size
    #[arg(long)]
    index: bool,
    /// Print what would be written and write nothing
    #[arg(long)]
    dry_run: bool,
    /// Overwrite config.toml and golden.toml when they already exist locally
    #[arg(long)]
    force: bool,
    /// Replace a memory store that already exists locally; the local one is kept beside it as `db.before-restore-<time>`
    #[arg(long)]
    memories: bool,
    /// Accept an encrypted manifest that carries no authentication tag, as every rhebok before manifest authentication wrote
    #[arg(long)]
    allow_unauthenticated_manifest: bool,
    /// Accept a manifest that says it is unencrypted although a backup key is configured; anyone who can write to the target can forge one
    #[arg(long)]
    allow_unencrypted_manifest: bool,
}

pub fn run(cfg: &Config, args: RestoreArgs) -> Result<()> {
    let RestoreArgs {
        generation,
        index,
        dry_run,
        force,
        memories,
        allow_unauthenticated_manifest,
        allow_unencrypted_manifest,
    } = args;
    let opts = backup::RestoreOptions {
        generation,
        index,
        dry_run,
        force,
        memories,
        allow_unauthenticated_manifest,
        allow_unencrypted_manifest,
    };
    if !backup::is_configured(cfg) {
        eprintln!("no backups configured");
        std::process::exit(1);
    }
    let key = backup::load_key(cfg)?;
    let target = &cfg.backup.targets[0];
    let remote = backup::remote_for(cfg, target)?;
    let stats = backup::restore_backup(cfg, remote.as_ref(), key.as_ref(), &opts)?;
    for line in restore_report(&stats, target, opts.dry_run) {
        println!("{line}");
    }
    for line in restore_warnings(&stats) {
        eprintln!("{line}");
    }
    Ok(())
}

fn restore_report(stats: &backup::RestoreStats, target: &str, dry_run: bool) -> Vec<String> {
    use crate::contexts::backup::MemoryOutcome;
    let verb = if dry_run { "would restore" } else { "restored" };
    let mut lines = vec![format!(
        "backup written {} on {} ({} on {target})",
        stats.created_at, stats.host, stats.generation
    )];
    lines.push(format!(
        "{verb} {} files{}{}",
        stats.files,
        if stats.index_restored {
            " and the index"
        } else {
            ""
        },
        if stats.skipped_existing > 0 {
            format!(
                " ({} already present; --force overwrites them)",
                stats.skipped_existing
            )
        } else {
            String::new()
        }
    ));
    match &stats.memory {
        MemoryOutcome::NotInBackup => lines.push("this backup holds no memory store".into()),
        MemoryOutcome::Restored => lines.push(format!("{verb} the memory store")),
        MemoryOutcome::Replaced { previous } => lines.push(format!(
            "{verb} the memory store over the local one, which {} kept at {}",
            if dry_run { "would be" } else { "is" },
            previous.display()
        )),
        MemoryOutcome::KeptLocal => lines
            .push("kept the local memory store; --memories replaces it with the backup's".into()),
        MemoryOutcome::Incompatible(_) => {}
    }
    lines
}

fn restore_warnings(stats: &backup::RestoreStats) -> Vec<String> {
    let mut lines = Vec::new();
    if stats.newer_generations > 0 {
        lines.push(format!(
            "warning: the latest pointer names {}, but the target holds {} newer generation(s). \
             Check the date above; pass --generation to restore a specific one.",
            stats.generation, stats.newer_generations
        ));
    }
    if let backup::MemoryOutcome::Incompatible(reason) = &stats.memory {
        lines.push(format!("warning: {reason}"));
    }
    lines
}

#[cfg(test)]
mod restore_output_tests {
    use super::{restore_report, restore_warnings};
    use crate::contexts::backup::{MemoryOutcome, RestoreStats};

    fn stats(memory: MemoryOutcome, newer_generations: usize) -> RestoreStats {
        RestoreStats {
            generation: "manifest/2026-01-02T03-04-05.006Z.json".into(),
            created_at: "2026-01-02T03:04:05.006Z".into(),
            host: "laptop".into(),
            newer_generations,
            files: 2,
            memory,
            ..RestoreStats::default()
        }
    }

    #[test]
    fn the_report_names_the_date_and_host_the_restored_manifest_was_written_on() {
        for dry_run in [true, false] {
            let lines = restore_report(&stats(MemoryOutcome::Restored, 0), "s3", dry_run);
            assert!(
                lines[0].contains("2026-01-02T03:04:05.006Z") && lines[0].contains("laptop"),
                "dry run {dry_run}: {lines:?}"
            );
        }
    }

    #[test]
    fn a_replaced_memory_store_is_reported_with_where_the_local_one_went() {
        let previous = std::path::PathBuf::from("/data/memory/db.before-restore-20260102T030405Z");
        let lines = restore_report(
            &stats(
                MemoryOutcome::Replaced {
                    previous: previous.clone(),
                },
                0,
            ),
            "s3",
            false,
        );
        assert!(
            lines
                .iter()
                .any(|l| l.contains(&previous.display().to_string())),
            "{lines:?}"
        );
    }

    #[test]
    fn an_older_generation_and_incompatible_memories_are_warned_about() {
        assert!(restore_warnings(&stats(MemoryOutcome::Restored, 0)).is_empty());
        let warnings = restore_warnings(&stats(
            MemoryOutcome::Incompatible("run `rhebok memory rebuild`".into()),
            3,
        ));
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("3 newer"), "{warnings:?}");
        assert!(
            warnings[1].contains("rhebok memory rebuild"),
            "{warnings:?}"
        );
    }
}
