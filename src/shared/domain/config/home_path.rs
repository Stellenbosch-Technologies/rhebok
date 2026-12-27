use std::path::PathBuf;

pub(crate) fn expand_tilde(p: &std::path::Path) -> PathBuf {
    if p == std::path::Path::new("~") {
        return directories::BaseDirs::new()
            .map(|b| b.home_dir().to_path_buf())
            .unwrap_or_else(|| p.to_path_buf());
    }
    match p.strip_prefix("~") {
        Ok(rest) => directories::BaseDirs::new()
            .map(|b| b.home_dir().join(rest))
            .unwrap_or_else(|| p.to_path_buf()),
        Err(_) => p.to_path_buf(),
    }
}
