use crate::contexts::backup::infrastructure::crypto::Key;
use crate::contexts::backup::infrastructure::remote::Remote;
use crate::contexts::backup::infrastructure::restore::{self, RestoreOptions, RestoreStats};
use crate::shared::domain::config::Config;
use anyhow::Result;

pub fn restore_backup(
    cfg: &Config,
    remote: &dyn Remote,
    key: Option<&Key>,
    opts: &RestoreOptions,
) -> Result<RestoreStats> {
    restore::restore(cfg, remote, key, opts)
}
