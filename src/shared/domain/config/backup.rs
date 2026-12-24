use crate::shared::domain::config::default_true;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct S3Config {
    pub bucket: String,
    pub region: String,
    #[serde(default = "default_s3_prefix")]
    pub prefix: String,
    /// A profile in `~/.aws/credentials`, not an environment variable.
    #[serde(default = "default_aws_profile")]
    pub profile: String,
    #[serde(default = "default_storage_class")]
    pub storage_class: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveConfig {
    #[serde(default)]
    pub folder_id: String,
    pub client_secret_file: PathBuf,
    /// `None` resolves lazily to `Config::drive_token_path()`.
    #[serde(default)]
    pub token_file: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub targets: Vec<String>,
    #[serde(default = "default_true")]
    pub include_index: bool,
    #[serde(default = "default_true")]
    pub encrypt: bool,
    #[serde(default)]
    pub key_file: Option<PathBuf>,
    #[serde(default = "default_keep_generations")]
    pub keep_generations: usize,
    #[serde(default = "default_keep_index")]
    pub keep_index: usize,
    #[serde(default)]
    pub s3: Option<S3Config>,
    #[serde(default)]
    pub drive: Option<DriveConfig>,
}

fn default_s3_prefix() -> String {
    "rhebok/".into()
}

fn default_aws_profile() -> String {
    "default".into()
}

fn default_storage_class() -> String {
    "STANDARD_IA".into()
}

fn default_keep_generations() -> usize {
    30
}

fn default_keep_index() -> usize {
    2
}

impl Default for BackupConfig {
    fn default() -> Self {
        BackupConfig {
            enabled: false,
            targets: Vec::new(),
            include_index: true,
            encrypt: true,
            key_file: None,
            keep_generations: default_keep_generations(),
            keep_index: default_keep_index(),
            s3: None,
            drive: None,
        }
    }
}
