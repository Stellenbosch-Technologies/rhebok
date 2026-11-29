use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub const MARK: &str =
    "# Added by rhebok install so your shell finds rhebok; rhebok uninstall removes it";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellProfile {
    pub home: PathBuf,
    pub shell: Option<String>,
    pub zdotdir: Option<PathBuf>,
}

impl ShellProfile {
    pub fn from_env(home: &Path) -> Option<ShellProfile> {
        if std::env::var_os("RHEBOK_NO_MODIFY_PATH").is_some_and(|v| !v.is_empty() && v != "0") {
            return None;
        }
        Some(ShellProfile {
            home: home.to_path_buf(),
            shell: std::env::var("SHELL").ok(),
            zdotdir: std::env::var_os("ZDOTDIR").map(PathBuf::from),
        })
    }

    fn shell_name(&self) -> &str {
        self.shell
            .as_deref()
            .and_then(|s| s.rsplit('/').next())
            .unwrap_or("")
    }

    fn fish_file(&self) -> PathBuf {
        self.home.join(".config/fish/conf.d/rhebok.fish")
    }

    pub fn files(&self) -> Vec<PathBuf> {
        match self.shell_name() {
            "zsh" => vec![self
                .zdotdir
                .clone()
                .unwrap_or_else(|| self.home.clone())
                .join(".zshrc")],
            "bash" => {
                let mut files = vec![self.home.join(".bashrc")];
                let login = self.home.join(".bash_profile");
                if login.is_file() {
                    files.push(login);
                } else {
                    files.push(self.home.join(".profile"));
                }
                files
            }
            "fish" => vec![self.fish_file()],
            _ => vec![self.home.join(".profile")],
        }
    }

    fn shown(&self, dir: &Path) -> String {
        match dir.strip_prefix(&self.home) {
            Ok(rest) if !rest.as_os_str().is_empty() => format!("$HOME/{}", rest.display()),
            _ => dir.display().to_string(),
        }
    }

    fn line_for(&self, file: &Path, dir: &Path) -> String {
        if file == self.fish_file() {
            format!("fish_add_path {}", dir.display())
        } else {
            format!("export PATH=\"{}:$PATH\"", self.shown(dir))
        }
    }

    pub fn add(&self, dir: &Path) -> Result<Vec<PathBuf>> {
        let mut written = Vec::new();
        for file in self.files() {
            let existing = match std::fs::read_to_string(&file) {
                Ok(s) => s,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(e) => return Err(e).with_context(|| format!("read {}", file.display())),
            };
            let dir_text = dir.display().to_string();
            if existing.contains(MARK)
                || existing.contains(&dir_text)
                || existing.contains(&self.shown(dir))
            {
                continue;
            }
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("create {}", parent.display()))?;
            }
            let mut text = existing;
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(MARK);
            text.push('\n');
            text.push_str(&self.line_for(&file, dir));
            text.push('\n');
            std::fs::write(&file, text).with_context(|| format!("write {}", file.display()))?;
            written.push(file);
        }
        Ok(written)
    }

    pub fn remove(&self) -> Vec<(PathBuf, Result<()>)> {
        let mut candidates = vec![
            self.zdotdir
                .clone()
                .unwrap_or_else(|| self.home.clone())
                .join(".zshrc"),
            self.home.join(".bashrc"),
            self.home.join(".bash_profile"),
            self.home.join(".profile"),
        ];
        candidates.dedup();
        let mut done = Vec::new();
        for file in candidates {
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            if !text.contains(MARK) {
                continue;
            }
            let kept = without_block(&text);
            let result =
                std::fs::write(&file, kept).with_context(|| format!("write {}", file.display()));
            done.push((file, result));
        }
        let fish = self.fish_file();
        if std::fs::read_to_string(&fish).is_ok_and(|t| t.contains(MARK)) {
            let result =
                std::fs::remove_file(&fish).with_context(|| format!("remove {}", fish.display()));
            done.push((fish, result));
        }
        done
    }
}

fn without_block(text: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim_end() == MARK {
            if out.ends_with("\n\n") {
                out.pop();
            }
            i += 2;
            continue;
        }
        out.push_str(lines[i]);
        i += 1;
    }
    out
}
