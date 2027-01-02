use crate::contexts::embedding::local_model::files;
use crate::contexts::embedding::reranker_server::{self as server, LABEL, MODEL, PROGRAM, SETUP};
use crate::contexts::installation::infrastructure::local::fetch_files;
use crate::contexts::installation::infrastructure::restart::{all_pids, argv_of, stop};
use crate::contexts::settings::edit::{update, Outcome};
use crate::shared::domain::config::Config;
use crate::shared::domain::config_patch::Patch;
use crate::shared::infrastructure::index_paths::IndexPaths;
use anyhow::{bail, Context, Result};
use std::io::Write;
use std::path::Path;
use toml_edit::value;

pub fn fetch_model(out: &mut dyn Write) -> Result<String> {
    fetch_files(
        LABEL,
        &server::model_root(files::HF_BASE),
        &server::model_dir(),
        &[MODEL],
        out,
    )
}

pub fn set_up(
    config_path: &Path,
    program: Option<&Path>,
    fetch: impl FnOnce() -> Result<String>,
) -> Result<Vec<String>> {
    let Some(program) = program else {
        bail!(
            "{PROGRAM} is not installed; install llama.cpp (on macOS: `brew install llama.cpp`), \
             then run `{SETUP}` again"
        );
    };
    let mut lines = vec![format!("server:   {}", program.display()), fetch()?];
    let current = Config::load_from(config_path).rerank.url;
    let kept = server::local_address(&current).is_some();
    let url = if kept {
        current.as_str()
    } else {
        server::DEFAULT_URL
    };
    if !kept && !current.trim().is_empty() {
        lines.push(format!("replaced: [rerank] url was {current}"));
    }
    write(
        config_path,
        Patch {
            set: vec![
                ("rerank.url".into(), value(url)),
                ("rerank.start_server".into(), value(true)),
            ],
            unset: vec!["rerank.scale".into()],
        },
    )?;
    lines.push(format!("reranker: on, at {url}"));
    Ok(lines)
}

pub fn switch_off(config_path: &Path) -> Result<()> {
    write(
        config_path,
        Patch {
            set: Vec::new(),
            unset: vec!["rerank.url".into(), "rerank.start_server".into()],
        },
    )
}

fn write(config_path: &Path, patch: Patch) -> Result<()> {
    match update(config_path, None, &patch)? {
        Outcome::Written { .. } => Ok(()),
        Outcome::Conflict { .. } => bail!(
            "{} changed while it was being written; try again",
            config_path.display()
        ),
        Outcome::Invalid(errors) => bail!(
            "could not change {}: {}",
            config_path.display(),
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        ),
    }
}

pub fn stop_servers(db: &Path) -> Result<Vec<u32>> {
    let model = db.with_file_name("models").join(LABEL).join(MODEL.local);
    let running: Vec<u32> = all_pids()
        .into_iter()
        .filter(|pid| argv_of(*pid).is_some_and(|argv| server::is_ours(&argv, &model)))
        .collect();
    for pid in &running {
        stop(*pid).with_context(|| format!("could not stop the reranker (pid {pid})"))?;
    }
    let _ = std::fs::remove_file(IndexPaths::of(db).reranker_starts());
    Ok(running)
}

pub fn status_line(cfg: &Config) -> Option<String> {
    let rerank = &cfg.rerank;
    if !rerank.is_on() {
        return None;
    }
    let state = match (server::health(&rerank.url), rerank.start_server) {
        (server::Health::Ready, _) => "running",
        (server::Health::Loading, _) => "loading its model",
        (server::Health::Down, true) => "not running; rhebok starts it at the next search",
        (server::Health::Down, false) => "NOT ANSWERING; searches keep the usual order",
    };
    Some(format!("{} ({state})", rerank.url))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_up_from(before: &str) -> (Config, Vec<String>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, before).unwrap();
        let program = Path::new("/bin/llama-server");
        let lines = set_up(&path, Some(program), || Ok("model: there".into())).unwrap();
        (Config::load_from(&path), lines)
    }

    #[test]
    fn setting_up_turns_the_reranker_and_its_server_on() {
        let (cfg, lines) = set_up_from("");
        assert_eq!(cfg.rerank.url, server::DEFAULT_URL);
        assert!(cfg.rerank.start_server);
        assert!(lines.contains(&"model: there".to_string()), "{lines:?}");
    }

    #[test]
    fn setting_up_keeps_a_local_port_and_says_when_it_replaces_another_server() {
        let (cfg, _) = set_up_from("[rerank]\nurl = \"http://127.0.0.1:9000\"\n");
        assert_eq!(cfg.rerank.url, "http://127.0.0.1:9000");
        let (cfg, lines) = set_up_from("[rerank]\nurl = \"http://far.example\"\n");
        assert_eq!(cfg.rerank.url, server::DEFAULT_URL);
        assert!(
            lines.iter().any(|l| l.contains("http://far.example")),
            "{lines:?}"
        );
    }

    #[test]
    fn a_failed_download_or_a_missing_server_changes_no_setting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "# mine\n").unwrap();
        let program = Path::new("/bin/llama-server");
        assert!(set_up(&path, Some(program), || bail!("offline")).is_err());
        let missing = set_up(&path, None, || Ok(String::new())).unwrap_err();
        assert!(missing.to_string().contains("install llama.cpp"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# mine\n");
    }

    #[test]
    fn switching_off_keeps_the_other_rerank_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "[rerank]\nurl = \"http://127.0.0.1:1\"\nstart_server = true\nweight = 0.3\n",
        )
        .unwrap();
        switch_off(&path).unwrap();
        let rerank = Config::load_from(&path).rerank;
        assert!(!rerank.is_on() && !rerank.start_server);
        assert_eq!(rerank.weight, 0.3);
    }

    #[test]
    fn status_says_nothing_when_off_and_who_starts_a_server_that_is_down() {
        let mut cfg = Config::default();
        assert_eq!(status_line(&cfg), None);
        cfg.rerank.url = "http://127.0.0.1:1".into();
        assert!(status_line(&cfg).unwrap().contains("NOT ANSWERING"));
        cfg.rerank.start_server = true;
        assert!(status_line(&cfg).unwrap().contains("rhebok starts it"));
    }
}
