use crate::shared::domain::config::{expand_tilde, Config};
use crate::shared::infrastructure::env_file;
use crate::shared::infrastructure::index_paths::IndexPaths;
use std::path::PathBuf;

impl Config {
    pub fn config_path() -> PathBuf {
        if let Ok(p) = std::env::var("RHEBOK_CONFIG") {
            return PathBuf::from(p);
        }
        directories::BaseDirs::new()
            .map(|b| b.config_dir().join("rhebok/config.toml"))
            .unwrap_or_else(|| PathBuf::from("rhebok.toml"))
    }

    pub fn db_path() -> PathBuf {
        if let Ok(p) = std::env::var("RHEBOK_DB") {
            return PathBuf::from(p);
        }
        directories::BaseDirs::new()
            .map(|b| b.data_dir().join("rhebok/db"))
            .unwrap_or_else(|| PathBuf::from("rhebok-db"))
    }

    pub fn backup_key_path(&self) -> PathBuf {
        self.backup
            .key_file
            .clone()
            .map(|p| expand_tilde(&p))
            .unwrap_or_else(|| Self::db_path().with_file_name("backup.key"))
    }

    pub fn drive_token_path(&self) -> PathBuf {
        self.backup
            .drive
            .as_ref()
            .and_then(|d| d.token_file.clone())
            .map(|p| expand_tilde(&p))
            .unwrap_or_else(|| Self::db_path().with_file_name("drive-token.json"))
    }

    pub fn backup_log_path() -> PathBuf {
        IndexPaths::of(Self::db_path()).backup_log()
    }

    /// Never fails: a missing or malformed config yields defaults, because the
    /// hook must degrade to silence rather than error.
    pub fn load() -> Config {
        Self::load_from(&Self::config_path())
    }

    pub fn load_from(config_path: &std::path::Path) -> Config {
        let mut cfg: Config = std::fs::read_to_string(config_path)
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default();
        // Nothing expands `~` on the way out of a TOML string, and
        // `Path::new("~/notes").exists()` is false — so the documented
        // `sources = ["~/notes"]` made `discover` hard-fail with "configured
        // source does not exist". Expand once, here, so every consumer
        // downstream (discovery, and prune's reachability test) compares real
        // absolute paths.
        cfg.sources = cfg.sources.iter().map(|p| expand_tilde(p)).collect();
        match env_file::resolve(config_path) {
            Ok(remote) => cfg.embed.remote = remote,
            Err(e) => cfg.embed.remote_error = Some(format!("{e:#}")),
        }
        cfg
    }
}

#[cfg(test)]
mod tests {
    //! `Config::load()` reads `RHEBOK_CONFIG`/`RHEBOK_DB` from the process environment,
    //! and `std::env::set_var` mutates that environment globally. Rust runs tests in
    //! parallel threads by default, so any two tests that each set these vars and then
    //! assert on them race with each other. Every env-var-dependent assertion below
    //! therefore lives in this single `#[test]` function, which the test harness runs
    //! on one thread — sequencing is achieved by construction, not by `#[serial]` or
    //! similar.
    use super::*;
    use crate::shared::domain::config::Surface;
    use std::ffi::{OsStr, OsString};
    use std::io::Write;

    /// RAII guard for a single process env var. Captures whatever was there
    /// before (possibly nothing), sets the new value immediately, and restores
    /// the prior state on `Drop` — including when the drop happens because a
    /// test panicked partway through. Without this, an `assert!` failure
    /// between `set_var` calls leaves `RHEBOK_CONFIG`/`RHEBOK_DB` set for the
    /// rest of the process, corrupting whatever test runs next.
    struct EnvGuard {
        key: &'static str,
        prior: Option<OsString>,
    }

    impl EnvGuard {
        fn set(key: &'static str, value: impl AsRef<OsStr>) -> Self {
            let prior = std::env::var_os(key);
            std::env::set_var(key, value);
            EnvGuard { key, prior }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            // Drop must not panic: a `Drop` that panics during unwinding
            // aborts the process instead of letting the original panic
            // propagate, which would defeat the whole point of this guard.
            match self.prior.take() {
                Some(v) => std::env::set_var(self.key, v),
                None => std::env::remove_var(self.key),
            }
        }
    }

    #[test]
    fn load_and_db_path_honour_and_survive_the_env() {
        // 1. RHEBOK_CONFIG pointing at a path that does not exist -> defaults, no panic.
        let missing = tempfile::tempdir()
            .unwrap()
            .path()
            .join("does-not-exist.toml");
        let _config_guard = EnvGuard::set("RHEBOK_CONFIG", &missing);
        let c = Config::load();
        assert_eq!(c.quality_for(Surface::Hook), 1);
        assert_eq!(c.quality_for(Surface::Mcp), 3);

        // 2. RHEBOK_CONFIG pointing at malformed TOML -> defaults, no panic.
        let mut bad = tempfile::NamedTempFile::new().unwrap();
        write!(bad, "[hook\nthis is not toml").unwrap();
        let _config_guard = EnvGuard::set("RHEBOK_CONFIG", bad.path());
        let c = Config::load();
        assert_eq!(c.quality_for(Surface::Hook), 1);
        assert_eq!(c.quality_for(Surface::Mcp), 3);

        // 3. RHEBOK_CONFIG pointing at a valid partial config -> values honoured,
        //    quality_for still correct through the asymmetric-default path.
        let mut partial = tempfile::NamedTempFile::new().unwrap();
        write!(partial, "[hook]\nthreshold = 0.65\n").unwrap();
        let _config_guard = EnvGuard::set("RHEBOK_CONFIG", partial.path());
        let c = Config::load();
        assert_eq!(c.hook.threshold, 0.65);
        assert_eq!(
            c.quality_for(Surface::Hook),
            1,
            "partial table must not collapse to tier 0"
        );
        assert_eq!(c.quality_for(Surface::Mcp), 3);

        // 4. RHEBOK_DB override is reflected by Config::db_path().
        let db_dir = tempfile::tempdir().unwrap();
        let db_path = db_dir.path().join("rhebok-db");
        let _db_guard = EnvGuard::set("RHEBOK_DB", &db_path);
        assert_eq!(Config::db_path(), db_path);
    }

    #[test]
    fn source_paths_expand_a_leading_tilde() {
        // `sources = ["~/notes"]` is what the README and the plugin docs tell
        // people to write, and nothing expands `~` on the way out of a TOML
        // string. `Path::new("~/notes").exists()` is false, so `discover`
        // aborted the whole run with "configured source does not exist" —
        // the documented configuration could not work at all.
        let home = directories::BaseDirs::new()
            .unwrap()
            .home_dir()
            .to_path_buf();

        let expanded = Config::expand_tilde_path(std::path::Path::new("~/notes"));
        assert_eq!(expanded, home.join("notes"));

        assert_eq!(Config::expand_tilde_path(std::path::Path::new("~")), home);

        // Only a LEADING tilde. An absolute path is untouched, and a `~` in the
        // middle of a path is a real directory name, not a home reference.
        let abs = std::path::Path::new("/srv/notes");
        assert_eq!(Config::expand_tilde_path(abs), abs);
        let mid = std::path::Path::new("/srv/~/notes");
        assert_eq!(Config::expand_tilde_path(mid), mid);
    }

    #[test]
    fn a_broken_env_file_is_carried_not_panicked() {
        let t = tempfile::tempdir().unwrap();
        let cfg_path = t.path().join("config.toml");
        std::fs::write(&cfg_path, "").unwrap();
        std::fs::write(t.path().join("env"), "RHEBOK_EMBED_URL=http://h:1\n").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(t.path().join("env"), std::fs::Permissions::from_mode(0o600))
                .unwrap();
        }
        let cfg = Config::load_from(&cfg_path);
        assert!(cfg.embed.remote.is_none());
        let err = cfg.embed.remote_error.expect("the failure must be carried");
        assert!(err.contains("RHEBOK_EMBED_MODEL"), "{err}");
    }

    #[test]
    fn a_complete_env_file_carries_the_remote_endpoint() {
        let t = tempfile::tempdir().unwrap();
        let cfg_path = t.path().join("config.toml");
        std::fs::write(&cfg_path, "").unwrap();
        std::fs::write(
            t.path().join("env"),
            "RHEBOK_EMBED_URL=http://h:1/\nRHEBOK_EMBED_MODEL=m\nRHEBOK_EMBED_TOKEN=tok\n",
        )
        .unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(t.path().join("env"), std::fs::Permissions::from_mode(0o600))
                .unwrap();
        }
        let cfg = Config::load_from(&cfg_path);
        assert!(
            cfg.embed.remote_error.is_none(),
            "{:?}",
            cfg.embed.remote_error
        );
        assert_eq!(
            cfg.embed.remote,
            Some(crate::shared::infrastructure::env_file::RemoteEmbed {
                url: "http://h:1".into(),
                model: "m".into(),
                token: Some("tok".into()),
            })
        );
    }

    #[test]
    fn a_config_with_no_env_file_beside_it_carries_no_remote() {
        let t = tempfile::tempdir().unwrap();
        let cfg_path = t.path().join("config.toml");
        std::fs::write(&cfg_path, "").unwrap();
        let cfg = Config::load_from(&cfg_path);
        assert!(cfg.embed.remote.is_none());
        assert!(cfg.embed.remote_error.is_none());
    }
}
