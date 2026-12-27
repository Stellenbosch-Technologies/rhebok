use crate::contexts::backup::crypto::Key;
use crate::contexts::backup::infrastructure::lock::BackupLock;
use crate::contexts::backup::infrastructure::prune::prune;
use crate::contexts::backup::infrastructure::stamp::write_stamp;
use crate::contexts::backup::infrastructure::targets::{is_configured, load_key, remote_for};
use crate::contexts::backup::infrastructure::upload::{back_up, BackupStats};
use crate::contexts::backup::remote::Remote;
use crate::shared::domain::config::Config;
use anyhow::Result;

#[derive(Debug)]
pub enum RunOutcome {
    Done(Vec<(String, BackupStats)>),
    Skipped(String),
    Failed(String),
}

impl RunOutcome {
    pub fn exit_code(&self) -> i32 {
        match self {
            RunOutcome::Done(_) => 0,
            RunOutcome::Failed(_) => 1,
            RunOutcome::Skipped(_) => 2,
        }
    }
}

pub fn run_all(cfg: &Config) -> RunOutcome {
    if !is_configured(cfg) {
        return RunOutcome::Skipped(
            "no backups configured (set `enabled = true` and `targets` under [backup])".into(),
        );
    }
    let db = Config::db_path();
    let Some(_lock) = BackupLock::acquire(&db) else {
        return RunOutcome::Skipped("another `rhebok backup` is already running".into());
    };
    let key = match load_key(cfg) {
        Ok(k) => k,
        Err(e) => return RunOutcome::Failed(format!("{e:#}")),
    };
    let remotes = cfg
        .backup
        .targets
        .iter()
        .map(|t| (t.clone(), remote_for(cfg, t)))
        .collect();
    run_targets(cfg, key.as_ref(), remotes)
}

pub fn run_targets(
    cfg: &Config,
    key: Option<&Key>,
    remotes: Vec<(String, Result<Box<dyn Remote>>)>,
) -> RunOutcome {
    let total = remotes.len();
    let mut done = Vec::new();
    let mut backup_failures = Vec::new();
    let mut prune_failures = Vec::new();
    for (target, remote) in remotes {
        let remote = match remote {
            Ok(r) => r,
            Err(e) => {
                backup_failures.push(format!("{target}: {e:#}"));
                continue;
            }
        };
        match back_up(cfg, remote.as_ref(), key) {
            Ok(stats) => {
                if let Err(e) = prune(
                    remote.as_ref(),
                    cfg.backup.keep_generations,
                    cfg.backup.keep_index,
                ) {
                    prune_failures.push(format!(
                        "{target}: the backup succeeded but pruning failed: {e:#}"
                    ));
                }
                done.push((target, stats));
            }
            Err(e) => backup_failures.push(format!("{target}: {e:#}")),
        }
    }
    if backup_failures.is_empty() {
        if let Err(e) = write_stamp(&Config::db_path()) {
            prune_failures.push(format!("could not write the backup stamp: {e:#}"));
        }
    }
    let failures: Vec<String> = backup_failures.into_iter().chain(prune_failures).collect();
    if failures.is_empty() {
        return RunOutcome::Done(done);
    }
    RunOutcome::Failed(format!(
        "{} of {total} targets backed up\n{}",
        done.len(),
        failures.join("\n")
    ))
}
