use crate::contexts::backup::remote::drive;
use crate::contexts::backup::{self, crypto, manifest};
use crate::shared::domain::config::Config;
use crate::shared::infrastructure::install_paths;
use anyhow::Result;
use clap::Subcommand;

#[derive(Subcommand)]
pub enum BackupAction {
    /// Generate the encryption key
    Init {
        /// Skip the confirmation prompt
        #[arg(long)]
        yes: bool,
    },
    /// Validate credentials and reachability the way cron will see them
    Check,
    /// Authorize Google Drive once, interactively, and create the backup folder
    Auth {
        #[arg(value_parser = ["drive"])]
        provider: String,
    },
    /// Show the last success, the targets, and how many generations each holds
    Status,
    /// Install or remove the crontab entry
    Schedule {
        /// A cron schedule
        #[arg(long, default_value = "0 13 * * *")]
        at: String,
        /// Remove the entry instead of installing it
        #[arg(long)]
        uninstall: bool,
    },
}

pub fn run(cfg: &Config, action: Option<BackupAction>) -> Result<()> {
    match action {
        None => once(cfg),
        Some(BackupAction::Init { yes }) => init(cfg, yes),
        Some(BackupAction::Check) => check(cfg),
        Some(BackupAction::Auth { provider: _ }) => auth_drive(cfg),
        Some(BackupAction::Status) => status(cfg),
        Some(BackupAction::Schedule { at, uninstall }) => schedule(&at, uninstall),
    }
}

fn once(cfg: &Config) -> Result<()> {
    let outcome = backup::run_all(cfg);
    let line = match &outcome {
        backup::RunOutcome::Done(targets) => {
            let summary = targets
                .iter()
                .map(|(name, s)| {
                    format!(
                        "{name}: {} uploaded, {} deduped, {} bytes, {}",
                        s.uploaded, s.deduped, s.bytes, s.generation
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            format!("ok  {summary}")
        }
        backup::RunOutcome::Skipped(why) => format!("skip  {why}"),
        backup::RunOutcome::Failed(why) => format!("fail  {why}"),
    };
    append_backup_log(&line);
    match outcome.exit_code() {
        0 => println!("{line}"),
        code => {
            eprintln!("{line}");
            std::process::exit(code);
        }
    }
    Ok(())
}

fn init(cfg: &Config, yes: bool) -> Result<()> {
    let path = cfg.backup_key_path();
    let key = crypto::Key::generate();
    key.save(&path)?;
    println!("backup key: {}", key.to_hex());
    println!();
    println!(
        "Written to {}. Please store this somewhere other than this machine: \
         a password manager, or paper.",
        path.display()
    );
    println!(
        "Without it, every backup made with this key is unrecoverable. `rhebok` cannot help you get it back."
    );
    if !yes {
        print!("Type `yes` once you have stored it: ");
        use std::io::Write;
        std::io::stdout().flush()?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if answer.trim() != "yes" {
            eprintln!("not confirmed; the key is still at {}", path.display());
            std::process::exit(1);
        }
    }
    Ok(())
}

fn check(cfg: &Config) -> Result<()> {
    backup::scrub_credential_env();
    if !backup::is_configured(cfg) {
        eprintln!("no backups configured");
        std::process::exit(2);
    }
    let mut failed = false;
    if let Err(e) = backup::load_key(cfg) {
        eprintln!("key:    FAILED  {e:#}");
        failed = true;
    }
    for target in &cfg.backup.targets {
        match backup::check_target(cfg, target) {
            Ok(place) => println!("{:<7} ok  {place}", format!("{target}:")),
            Err(e) => {
                eprintln!("{:<7} FAILED  {e:#}", format!("{target}:"));
                failed = true;
            }
        }
    }
    if failed {
        std::process::exit(1);
    }
    Ok(())
}

fn auth_drive(cfg: &Config) -> Result<()> {
    let table = cfg
        .backup
        .drive
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("no [backup.drive] table in your config"))?;
    let token = cfg.drive_token_path();
    let folder_id = drive::authorize(
        &Config::expand_tilde_path(&table.client_secret_file),
        &token,
        &table.folder_id,
    )?;
    println!("authorized; token written to {}", token.display());
    if table.folder_id.is_empty() {
        println!(
            "created the Drive folder \"{}\". Add this under [backup.drive] in {}:",
            drive::FOLDER_NAME,
            Config::config_path().display()
        );
        println!();
        println!("folder_id = \"{folder_id}\"");
        println!();
    }
    println!(
        "If backups stop working in about a week, the OAuth app is still in \"Testing\" status; \
         set it to \"In production\" in the Google Cloud console."
    );
    Ok(())
}

fn status(cfg: &Config) -> Result<()> {
    let db = Config::db_path();
    println!(
        "last backup: {}",
        backup::describe_age(backup::read_stamp(&db))
    );
    println!("targets:     {}", cfg.backup.targets.join(", "));
    println!("encrypted:   {}", cfg.backup.encrypt);
    println!("key:         {}", cfg.backup_key_path().display());
    if cfg.backup.drive.is_some() {
        match std::fs::metadata(cfg.drive_token_path()).and_then(|m| m.modified()) {
            Ok(t) => println!(
                "drive token: refreshed {}",
                backup::describe_age(Some(t.into()))
            ),
            Err(_) => println!("drive token: missing; run `rhebok backup auth drive`"),
        }
    }
    for target in &cfg.backup.targets {
        let counted = backup::remote_for(cfg, target).and_then(|r| r.list("manifest/"));
        match counted {
            Ok(objects) => println!(
                "{target}: {} generations",
                objects
                    .iter()
                    .filter(|o| o.key != manifest::Manifest::latest_key())
                    .count()
            ),
            Err(e) => println!("{target}: unreachable ({e:#})"),
        }
    }
    Ok(())
}

fn schedule(at: &str, uninstall: bool) -> Result<()> {
    let exe = backup::schedule_executable(
        &install_paths::Paths::from_env().bin,
        std::env::current_exe()?,
    );
    let explicit = std::env::var_os("RHEBOK_CONFIG").map(std::path::PathBuf::from);
    let line = backup::cron_line(at, &exe, explicit.as_deref())?;
    let existing = std::process::Command::new("crontab")
        .arg("-l")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let body = backup::crontab_with(&existing, (!uninstall).then_some(line.as_str()));
    let mut child = std::process::Command::new("crontab")
        .arg("-")
        .stdin(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| {
            anyhow::anyhow!("could not run `crontab`; is cron available on this machine? {e}")
        })?;
    {
        use std::io::Write;
        child
            .stdin
            .as_mut()
            .expect("stdin was piped")
            .write_all(body.as_bytes())?;
    }
    let status = child.wait()?;
    if !status.success() {
        return Err(anyhow::anyhow!("`crontab -` exited with {status}"));
    }
    if uninstall {
        println!("removed the rhebok-backup crontab entry");
    } else {
        println!("installed: {line}");
        println!(
            "Cron does not run while the machine is asleep and does not catch up afterwards. \
             Pick an hour this machine is awake; `rhebok status` shows how long it has been since \
             the last successful backup."
        );
    }
    Ok(())
}

fn append_backup_log(line: &str) {
    use std::io::Write;
    let path = Config::backup_log_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(
            f,
            "{}  {}",
            chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            line.lines().collect::<Vec<_>>().join(" | ")
        );
    }
}
