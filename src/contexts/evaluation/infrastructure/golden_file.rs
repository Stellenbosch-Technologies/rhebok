use crate::shared::domain::config::Config;
use anyhow::{Context, Result};
use std::path::Path;

/// Where the golden set lives.
///
/// This was the cwd-relative `tests/golden.toml`, so `rhebok bench` only worked
/// from inside the development repository — while the docs tell every user to
/// run it to calibrate their threshold. It now resolves beside the config,
/// falls back to the repo copy so development is unaffected, and can be pointed
/// anywhere with `RHEBOK_GOLDEN`.
pub fn golden_path() -> std::path::PathBuf {
    if let Ok(p) = std::env::var("RHEBOK_GOLDEN") {
        return std::path::PathBuf::from(p);
    }
    let beside_config = Config::config_path().with_file_name("golden.toml");
    if beside_config.exists() {
        return beside_config;
    }
    std::path::PathBuf::from("tests/golden.toml")
}

pub(crate) fn read_golden_set(golden_file: &Path) -> Result<String> {
    std::fs::read_to_string(golden_file).with_context(|| {
        format!(
            "could not read golden set at `{p}`.\n\
             `rhebok bench` measures recall against a set of (query, expected document)\n\
             pairs; without it there is nothing to measure. Create `{p}` with\n\
             entries like:\n\n\
             [[case]]\n\
             query = \"...\"\n\
             expect = \"file:///notes/your-note.md\"\n\n\
             A case may name several acceptable answers with\n\
             `expect_any = [\"file:///a.md\", \"file:///b.md\"]`, or assert that the\n\
             corpus should answer nothing with `expect_none = true` — those are\n\
             what calibrate the hook threshold.\n\n\
             Or point `RHEBOK_GOLDEN` at one you already have.",
            p = golden_file.display()
        )
    })
}

pub(crate) fn read_golden_set_to_check(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| {
        format!(
            "could not read golden set at `{p}`. Run `rhebok golden init` to write a\n\
             starter set seeded with real documents from your own index.",
            p = path.display()
        )
    })
}

pub(crate) fn write_golden_set(path: &Path, body: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("could not create `{}`", dir.display()))?;
    }
    std::fs::write(path, body).with_context(|| format!("could not write `{}`", path.display()))
}
