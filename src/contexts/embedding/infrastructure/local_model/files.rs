use crate::shared::domain::config::Config;
use crate::shared::infrastructure::sha256;
use anyhow::{anyhow, Context, Result};
use sha2::{Digest, Sha256};
use std::fmt;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

pub const REPO: &str = "onnx-community/embeddinggemma-2-ONNX";
pub const REVISION: &str = "daa72c51243991dfcaf9f9137d2c573d8f7790c0";
pub const HF_BASE: &str = "https://huggingface.co";

const STAMP: &str = "verified";

#[derive(Debug, Clone, Copy)]
pub struct FileSpec {
    pub remote: &'static str,
    pub local: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
}

pub const FILES: [FileSpec; 3] = [
    FileSpec {
        remote: "onnx/model.onnx",
        local: "model.onnx",
        sha256: "bc47de15f81208a5c99e5ab10f746d5e33b51ea228b7dc0bef9c133a94f1c1c3",
        bytes: 421421,
    },
    FileSpec {
        remote: "onnx/model.onnx_data",
        local: "model.onnx_data",
        sha256: "9fd452bfc6916e5a92f080f8dada35598ca4512b21c65897d4c5974d5f9630a2",
        bytes: 1084170240,
    },
    FileSpec {
        remote: "tokenizer.json",
        local: "tokenizer.json",
        sha256: "4d777ef5bdc1aa36227abdfb77c3e49e7b9c892d16e1b6bda41c393504828be4",
        bytes: 32170510,
    },
];

pub fn model_dir() -> PathBuf {
    Config::db_path()
        .with_file_name("models")
        .join("embeddinggemma-2")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilesProblem {
    Missing(String),
    Mismatch(String),
    WrongSize(String),
}

impl fmt::Display for FilesProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fix = "run rhebok install --embed-backend local";
        match self {
            FilesProblem::Missing(name) => {
                write!(f, "the local embedding model file {name} is missing \u{2014} {fix}")
            }
            FilesProblem::Mismatch(name) => write!(
                f,
                "the local embedding model file {name} does not match its pinned checksum \u{2014} {fix}"
            ),
            FilesProblem::WrongSize(name) => write!(
                f,
                "the local embedding model file {name} is not the size it was pinned at \u{2014} {fix}"
            ),
        }
    }
}

impl std::error::Error for FilesProblem {}

fn hash_file(path: &Path) -> std::io::Result<String> {
    sha256::hex_of_file(path)
}

fn stamp_line(dir: &Path, file: &FileSpec) -> Option<String> {
    let meta = std::fs::metadata(dir.join(file.local)).ok()?;
    let mtime = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(format!(
        "{} {} {}",
        file.local,
        meta.len(),
        mtime.as_nanos()
    ))
}

fn stamp_text(dir: &Path, files: &[FileSpec]) -> Option<String> {
    let mut text = String::new();
    for file in files {
        text.push_str(&stamp_line(dir, file)?);
        text.push('\n');
    }
    Some(text)
}

fn write_stamp(dir: &Path, files: &[FileSpec]) {
    if let Some(text) = stamp_text(dir, files) {
        let _ = std::fs::write(dir.join(STAMP), text);
    }
}

pub fn all_present(dir: &Path) -> bool {
    first_missing(dir).is_none()
}

pub fn first_problem_by_stat(dir: &Path) -> Option<FilesProblem> {
    FILES
        .iter()
        .find_map(|file| match std::fs::metadata(dir.join(file.local)) {
            Ok(meta) if meta.is_file() && meta.len() == file.bytes => None,
            Ok(meta) if meta.is_file() => Some(FilesProblem::WrongSize(file.local.to_string())),
            _ => Some(FilesProblem::Missing(file.local.to_string())),
        })
}

pub fn first_missing(dir: &Path) -> Option<FilesProblem> {
    FILES
        .iter()
        .find(|file| !dir.join(file.local).is_file())
        .map(|file| FilesProblem::Missing(file.local.to_string()))
}

pub fn verify(dir: &Path) -> Result<(), FilesProblem> {
    verify_against(dir, &FILES)
}

pub fn verify_hashing(dir: &Path) -> Result<(), FilesProblem> {
    hash_all(dir, &FILES)
}

pub fn verify_against(dir: &Path, files: &[FileSpec]) -> Result<(), FilesProblem> {
    check_present(dir, files)?;
    let current = stamp_text(dir, files);
    if let (Some(current), Ok(stamped)) = (&current, std::fs::read_to_string(dir.join(STAMP))) {
        if *current == stamped {
            return Ok(());
        }
    }
    hash_all(dir, files)
}

fn check_present(dir: &Path, files: &[FileSpec]) -> Result<(), FilesProblem> {
    for file in files {
        if !dir.join(file.local).is_file() {
            return Err(FilesProblem::Missing(file.local.to_string()));
        }
    }
    Ok(())
}

fn hash_all(dir: &Path, files: &[FileSpec]) -> Result<(), FilesProblem> {
    check_present(dir, files)?;
    for file in files {
        match hash_file(&dir.join(file.local)) {
            Ok(hex) if hex == file.sha256 => {}
            Ok(_) => return Err(FilesProblem::Mismatch(file.local.to_string())),
            Err(_) => return Err(FilesProblem::Missing(file.local.to_string())),
        }
    }
    write_stamp(dir, files);
    Ok(())
}

fn partial_dir(dir: &Path) -> PathBuf {
    let mut name = dir.as_os_str().to_owned();
    name.push(".partial");
    PathBuf::from(name)
}

fn already_verifies(dir: &Path, file: &FileSpec) -> bool {
    matches!(hash_file(&dir.join(file.local)), Ok(hex) if hex == file.sha256)
}

pub const STALL_LIMIT: Duration = Duration::from_secs(30);

fn fetch(
    client: &reqwest::blocking::Client,
    url: &str,
    file: &FileSpec,
    target: &Path,
    progress: &mut dyn FnMut(&str, u64, Option<u64>),
) -> Result<()> {
    let mut response = client
        .get(url)
        .send()
        .with_context(|| format!("could not fetch {}", file.local))?;
    if !response.status().is_success() {
        return Err(anyhow!(
            "could not fetch {}: the server answered {}",
            file.local,
            response.status()
        ));
    }
    let total = response.content_length();
    let mut out = std::fs::File::create(target)
        .with_context(|| format!("could not create {}", target.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut got = 0u64;
    loop {
        let n = response
            .read(&mut buf)
            .with_context(|| format!("the download of {} broke off", file.local))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])
            .with_context(|| format!("could not write {}", target.display()))?;
        got += n as u64;
        progress(file.local, got, total);
    }
    out.sync_all()?;
    if hex::encode(hasher.finalize()) != file.sha256 {
        return Err(anyhow!(
            "{} does not match its pinned checksum; the download was discarded",
            file.local
        ));
    }
    Ok(())
}

pub fn download_from(
    base: &str,
    dir: &Path,
    files: &[FileSpec],
    progress: &mut dyn FnMut(&str, u64, Option<u64>),
) -> Result<()> {
    download_within(base, dir, files, STALL_LIMIT, progress)
}

pub fn download_within(
    base: &str,
    dir: &Path,
    files: &[FileSpec],
    stall: Duration,
    progress: &mut dyn FnMut(&str, u64, Option<u64>),
) -> Result<()> {
    download_all(&root_url(base, REPO, REVISION), dir, files, stall, progress)
}

pub fn root_url(base: &str, repo: &str, revision: &str) -> String {
    format!("{base}/{repo}/resolve/{revision}")
}

pub fn download_all(
    root: &str,
    dir: &Path,
    files: &[FileSpec],
    stall: Duration,
    progress: &mut dyn FnMut(&str, u64, Option<u64>),
) -> Result<()> {
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(stall)
        .timeout(stall)
        .build()?;
    let partial = partial_dir(dir);
    std::fs::create_dir_all(&partial)
        .with_context(|| format!("could not create {}", partial.display()))?;
    let mut fetched: Vec<&FileSpec> = Vec::new();
    for file in files {
        if already_verifies(dir, file) {
            continue;
        }
        if !already_verifies(&partial, file) {
            let url = format!("{root}/{}", file.remote);
            let target = partial.join(file.local);
            if let Err(e) = fetch(&client, &url, file, &target, progress) {
                let _ = std::fs::remove_file(&target);
                return Err(e);
            }
        }
        fetched.push(file);
    }
    std::fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
    for file in fetched {
        std::fs::rename(partial.join(file.local), dir.join(file.local))
            .with_context(|| format!("could not move {} into place", file.local))?;
    }
    let _ = std::fs::remove_dir_all(&partial);
    write_stamp(dir, files);
    Ok(())
}
