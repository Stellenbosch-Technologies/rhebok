use rust_embed::RustEmbed;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(RustEmbed)]
#[folder = "integrations/hermes"]
struct Templates;

const BIN_MARKER: &str = "RHEBOK_BIN = None";
pub const MARKER: &str = ".rhebok-plugin";
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn fnv_byte(hash: u64, byte: u8) -> u64 {
    (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
}

fn hash_files(files: &BTreeMap<String, Vec<u8>>) -> u64 {
    let mut hash = FNV_OFFSET;
    for (name, bytes) in files {
        hash = name
            .as_bytes()
            .iter()
            .fold(hash, |hash, byte| fnv_byte(hash, *byte));
        hash = fnv_byte(hash, 0);
        hash = bytes.iter().fold(hash, |hash, byte| fnv_byte(hash, *byte));
        hash = fnv_byte(hash, 0);
    }
    hash
}

pub fn fingerprint(files: &BTreeMap<String, Vec<u8>>) -> u64 {
    hash_files(files)
}

pub fn render() -> Vec<(String, Vec<u8>)> {
    Templates::iter()
        .filter(|name| {
            !name.starts_with("tests/")
                && !name.starts_with("__pycache__/")
                && !name.starts_with(".pytest_cache/")
                && !name.ends_with(".pyc")
        })
        .map(|name| {
            let data = Templates::get(&name).expect("iterated name exists").data;
            (name.into_owned(), data.into_owned())
        })
        .collect()
}

fn with_version(bytes: &[u8], version: &str) -> Vec<u8> {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::new();
    for line in text.lines() {
        if line.trim_start().starts_with("version:") {
            out.push_str(&format!("version: \"{version}\"\n"));
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.into_bytes()
}

pub fn materialize(bin: &Path) -> Vec<(String, Vec<u8>)> {
    materialize_with(bin, env!("CARGO_PKG_VERSION"))
}

pub fn materialize_with(bin: &Path, version: &str) -> Vec<(String, Vec<u8>)> {
    let bin_path = bin.to_string_lossy().into_owned();
    let bin_literal = format!(
        "RHEBOK_BIN = {}",
        serde_json::to_string(&bin_path).expect("a path is always valid JSON")
    );
    render()
        .into_iter()
        .map(|(name, bytes)| {
            let bytes = if name == "__init__.py" {
                String::from_utf8_lossy(&bytes)
                    .replace(BIN_MARKER, &bin_literal)
                    .into_bytes()
            } else {
                bytes
            };
            let bytes = if name == "plugin.yaml" {
                with_version(&bytes, version)
            } else {
                bytes
            };
            (name, bytes)
        })
        .collect()
}

pub fn write(dir: &Path, bin: &Path) -> std::io::Result<()> {
    let files: BTreeMap<String, Vec<u8>> = materialize(bin).into_iter().collect();
    std::fs::create_dir_all(dir)?;
    for (rel, bytes) in &files {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, bytes)?;
    }
    let marker = format!("{:016x}\n", fingerprint(&files));
    std::fs::write(dir.join(MARKER), marker)
}
