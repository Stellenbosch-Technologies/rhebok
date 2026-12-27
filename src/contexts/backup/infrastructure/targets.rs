use crate::contexts::backup::crypto::Key;
use crate::contexts::backup::remote::{self, Remote};
use crate::shared::domain::config::{self, Config};
use anyhow::Result;

pub fn is_configured(cfg: &Config) -> bool {
    cfg.backup.enabled && !cfg.backup.targets.is_empty()
}

pub fn load_key(cfg: &Config) -> Result<Option<Key>> {
    if !cfg.backup.encrypt {
        return Ok(None);
    }
    let path = cfg.backup_key_path();
    if !path.exists() {
        return Err(anyhow::anyhow!(
            "encryption is on but there is no key at `{}`.\n\
             Run `rhebok backup init` once: it generates the key, prints it, and asks you to \
             store a copy somewhere other than this machine.",
            path.display()
        ));
    }
    Ok(Some(Key::load(&path)?))
}

fn s3_table(cfg: &Config) -> Result<&config::S3Config> {
    cfg.backup
        .s3
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("`targets` lists \"s3\" but there is no [backup.s3] table"))
}

fn drive_table(cfg: &Config) -> Result<&config::DriveConfig> {
    cfg.backup.drive.as_ref().ok_or_else(|| {
        anyhow::anyhow!("`targets` lists \"drive\" but there is no [backup.drive] table")
    })
}

fn unknown_target(other: &str) -> anyhow::Error {
    anyhow::anyhow!("unknown backup target `{other}`; supported targets are \"s3\" and \"drive\"")
}

pub fn remote_for(cfg: &Config, target: &str) -> Result<Box<dyn Remote>> {
    match target {
        "s3" => Ok(Box::new(remote::s3::S3Remote::new(s3_table(cfg)?)?)),
        "drive" => Ok(Box::new(remote::drive::DriveRemote::new(
            drive_table(cfg)?,
            &cfg.drive_token_path(),
        )?)),
        other => Err(unknown_target(other)),
    }
}

pub fn check_target(cfg: &Config, target: &str) -> Result<String> {
    match target {
        "s3" => {
            let table = s3_table(cfg)?;
            remote::s3::S3Remote::new(table)?.check()?;
            Ok(format!("s3://{}/{}", table.bucket, table.prefix))
        }
        "drive" => {
            let table = drive_table(cfg)?;
            remote::drive::DriveRemote::new(table, &cfg.drive_token_path())?.check()?;
            Ok(format!("folder {}", table.folder_id))
        }
        other => Err(unknown_target(other)),
    }
}

pub const SHELL_ONLY_CREDENTIAL_VARS: [&str; 7] = [
    "AWS_ACCESS_KEY_ID",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
    "AWS_PROFILE",
    "AWS_REGION",
    "AWS_DEFAULT_REGION",
    "GOOGLE_APPLICATION_CREDENTIALS",
];

pub fn scrub_credential_env() {
    for var in SHELL_ONLY_CREDENTIAL_VARS {
        std::env::remove_var(var);
    }
}
