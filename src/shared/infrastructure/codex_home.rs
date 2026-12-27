use std::path::{Path, PathBuf};

pub fn codex_home() -> PathBuf {
    let home = directories::BaseDirs::new()
        .map(|b| b.home_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    codex_home_from(std::env::var_os("CODEX_HOME"), &home)
}

pub fn codex_home_from(codex_home_var: Option<std::ffi::OsString>, home: &Path) -> PathBuf {
    codex_home_var
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"))
}
