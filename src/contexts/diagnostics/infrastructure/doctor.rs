use crate::contexts::embedding::ollama::{probe, OllamaState};
use crate::shared::domain::config::{Config, EmbedConfig, KeepAlive};
use crate::shared::domain::model::Chunk;
use crate::shared::infrastructure::pack::{records, vectors};
use crate::shared::infrastructure::store::IndexReader;
use anyhow::Result;

const PROMPT_EMBED_BUDGET: std::time::Duration = std::time::Duration::from_secs(4);

pub(crate) type SearchIsReady = fn(&Config) -> Result<()>;

fn line(ok: bool, what: &str, detail: &str) -> bool {
    println!("{} {what}: {detail}", if ok { "ok  " } else { "FAIL" });
    ok
}

fn skipped(what: &str, detail: &str) {
    println!("--   {what}: {detail}");
}

fn warn(what: &str, detail: &str) {
    println!("WARN {what}: {detail}");
}

const EIGHT_GIB: u64 = 8 * 1024 * 1024 * 1024;

#[cfg(target_os = "macos")]
fn total_memory_bytes() -> Option<u64> {
    let name = c"hw.memsize";
    let mut value: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    let ret = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            &mut value as *mut u64 as *mut std::ffi::c_void,
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (ret == 0).then_some(value)
}

#[cfg(target_os = "linux")]
fn total_memory_bytes() -> Option<u64> {
    let content = std::fs::read_to_string("/proc/meminfo").ok()?;
    content.lines().find_map(|line| {
        let rest = line.strip_prefix("MemTotal:")?;
        let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
        Some(kb * 1024)
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn total_memory_bytes() -> Option<u64> {
    None
}

fn local_keep_alive(embed: &EmbedConfig) -> Option<&KeepAlive> {
    (embed.remote.is_none() && embed.remote_error.is_none()).then_some(&embed.keep_alive)
}

fn memory_summary(total: u64, keep_alive: Option<&KeepAlive>) -> String {
    let gib = total as f64 / (1024.0 * 1024.0 * 1024.0);
    match keep_alive {
        Some(keep_alive) => {
            format!("{gib:.1} GiB total; embedding model keep_alive is `{keep_alive}`")
        }
        None => format!("{gib:.1} GiB total; embedding runs on the remote endpoint"),
    }
}

fn low_memory_warning(total: u64, keep_alive: Option<&KeepAlive>) -> Option<String> {
    let keep_alive = keep_alive?;
    (total < EIGHT_GIB).then(|| {
        format!(
            "under 8 GiB — the embedding model stays resident for `keep_alive` \
             (currently `{keep_alive}`); set a shorter value in `[embed] keep_alive`, cold \
             loads then cost ~2 s on the first prompt after it expires"
        )
    })
}

fn report_memory_and_keep_alive(cfg: &Config) {
    let Some(total) = total_memory_bytes() else {
        return;
    };
    let keep_alive = local_keep_alive(&cfg.embed);
    line(true, "memory", &memory_summary(total, keep_alive));
    if let Some(detail) = low_memory_warning(total, keep_alive) {
        warn("memory", &detail);
    }
}

fn report_prompt_injectors(cfg: &Config) {
    let Some(home) = directories::BaseDirs::new().map(|b| b.home_dir().join(".claude")) else {
        return;
    };
    let found = crate::contexts::agents::prehook::prompt_injectors(&home);
    match found.len() {
        0 if cfg.prehook.injector == crate::shared::domain::prehook_config::Injector::Off => {
            line(
                true,
                "prompt hook",
                "none registered, and `[prehook] injector` is off",
            );
        }
        0 => warn(
            "prompt hook",
            "no rhebok prompt hook is registered with Claude Code; run `rhebok install`",
        ),
        1 => {
            line(
                true,
                "prompt hook",
                &format!("{}; injector: {}", found[0], cfg.prehook.injector.as_str()),
            );
        }
        _ => warn(
            "prompt hook",
            &format!(
                "{} prompt hooks run rhebok, br8n or brain, so every prompt is searched and injected \
                 more than once; keep one and uninstall the others:\n    {}",
                found.len(),
                found.join("\n    ")
            ),
        ),
    }
}

pub fn run(cfg: &Config, search_is_ready: SearchIsReady) -> Result<bool> {
    report_memory_and_keep_alive(cfg);
    report_prompt_injectors(cfg);
    for warning in crate::contexts::projects::import_warnings(cfg) {
        warn("projects", &warning);
    }
    let mut all = true;
    let env = crate::shared::infrastructure::env_file::env_path(&Config::config_path());
    let env_state = if env.exists() { "present" } else { "absent" };

    if let Some(e) = &cfg.embed.remote_error {
        return Ok(line(false, "env file", e));
    }
    if cfg.embed.backend == crate::shared::domain::config::EmbedBackend::Local {
        return run_local(cfg, &env, env_state, search_is_ready);
    }
    let Some(remote) = cfg.embed.remote.clone() else {
        return Ok(line(
            true,
            "env file",
            &format!(
                "{} {env_state}, RHEBOK_EMBED_URL unset — embedding on local ollama",
                env.display()
            ),
        ));
    };
    all &= line(
        true,
        "env file",
        &format!(
            "{} {env_state}; RHEBOK_EMBED_URL and MODEL resolved, {}",
            env.display(),
            if remote.token.is_some() {
                "TOKEN set (not shown)"
            } else {
                "no TOKEN, so no Authorization header is sent"
            }
        ),
    );

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()?;
    let listed = crate::contexts::embedding::probe::authorized(
        client.get(format!("{}/v1/models", remote.url)),
        remote.token.as_deref(),
    )
    .send();
    match listed {
        Err(e) => {
            all &= line(
                false,
                "endpoint",
                &format!("{} unreachable: {e}", remote.url),
            )
        }
        Ok(r)
            if r.status() == reqwest::StatusCode::UNAUTHORIZED
                || r.status() == reqwest::StatusCode::FORBIDDEN =>
        {
            all &= line(
                false,
                "endpoint",
                &format!("token rejected ({})", r.status()),
            )
        }
        Ok(r) if !r.status().is_success() => {
            all &= line(
                false,
                "endpoint",
                &format!("{} answered {} to /v1/models", remote.url, r.status()),
            )
        }
        Ok(r) => match r.json::<serde_json::Value>() {
            Err(e) => {
                all &= line(
                    false,
                    "endpoint",
                    &format!("{} sent a model list that is not JSON: {e}", remote.url),
                )
            }
            Ok(body) => {
                let names: Vec<String> = body["data"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|m| m["id"].as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                all &= line(true, "endpoint", &format!("{} reachable", remote.url));
                all &= line(
                    names.contains(&remote.model),
                    "model",
                    &format!("{} ({} served)", remote.model, names.len()),
                );
            }
        },
    }

    all &= embed_checks(cfg, search_is_ready)?;
    Ok(all)
}

const AGREEMENT_TEXTS: [&str; 3] = [
    "PgBouncer runs in transaction mode and drops session state.",
    "How do I rotate the signing key without logging everyone out?",
    "Quarterly planning notes: ship the importer, defer the dashboard rewrite.",
];

const AGREEMENT_FLOOR: f32 = 0.999;

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    dot / (norm(a) * norm(b)).max(f32::MIN_POSITIVE)
}

fn agreement_cosines(cfg: &Config) -> Result<Vec<f32>> {
    use crate::contexts::embedding::Embedder;
    let texts: Vec<String> = AGREEMENT_TEXTS.iter().map(|t| t.to_string()).collect();
    let ollama =
        crate::contexts::embedding::OllamaEmbedder::new(&cfg.embed).embed_documents(&texts)?;
    let local = crate::contexts::embedding::local::LocalEmbedder::new(&cfg.embed)
        .embed_documents(&texts)?;
    Ok(ollama
        .iter()
        .zip(&local)
        .map(|(a, b)| cosine(a, b))
        .collect())
}

fn backend_agreement(cfg: &Config, local_usable: bool) -> bool {
    let url = &cfg.embed.ollama_url;
    match probe(url, std::slice::from_ref(&cfg.embed.model)) {
        OllamaState::Unreachable(_) => skipped(
            "backend agreement",
            &format!(
                "not checked \u{2014} ollama is unreachable at {url}, and the local backend does not need it"
            ),
        ),
        OllamaState::Reachable { missing } if !missing.is_empty() => skipped(
            "backend agreement",
            &format!("not checked \u{2014} ollama at {url} does not have {}", cfg.embed.model),
        ),
        OllamaState::Reachable { .. } if !local_usable => skipped(
            "backend agreement",
            "not checked \u{2014} the local model is not ready, see the checks above",
        ),
        OllamaState::Reachable { .. } => {
            return match agreement_cosines(cfg) {
                Err(e) => line(false, "backend agreement", &format!("{e:#}")),
                Ok(cosines) => {
                    let shown: Vec<String> = cosines.iter().map(|c| format!("{c:.4}")).collect();
                    line(
                        cosines.iter().all(|c| *c >= AGREEMENT_FLOOR),
                        "backend agreement",
                        &format!(
                            "cosine {} between ollama and the local model on {} fixed texts (floor {AGREEMENT_FLOOR})",
                            shown.join(", "),
                            cosines.len()
                        ),
                    )
                }
            };
        }
    }
    true
}

fn run_local(
    cfg: &Config,
    env: &std::path::Path,
    env_state: &str,
    search_is_ready: SearchIsReady,
) -> Result<bool> {
    let mut all = line(
        true,
        "env file",
        &format!(
            "{} {env_state}; embedding on the local model (backend = \"local\")",
            env.display()
        ),
    );
    if let Err(e) = crate::contexts::embedding::for_config(&cfg.embed) {
        return Ok(line(false, "local embed", &format!("{e:#}")));
    }
    let dir = crate::contexts::embedding::local_model::files::model_dir();
    let files = crate::contexts::embedding::local_model::files::verify_hashing(&dir);
    all &= match &files {
        Ok(()) => line(true, "model files", &format!("{} verified", dir.display())),
        Err(problem) => line(false, "model files", &problem.to_string()),
    };
    let runtime = runtime_check(cfg);
    all &= runtime;
    let usable = files.is_ok() && runtime;
    if usable {
        all &= embed_checks(cfg, search_is_ready)?;
    }
    all &= backend_agreement(cfg, usable);
    Ok(all)
}

#[cfg(feature = "onnx")]
fn runtime_check(cfg: &Config) -> bool {
    match crate::contexts::embedding::onnx::ensure_loaded() {
        Ok(()) => line(
            true,
            "onnx runtime",
            &format!(
                "loaded from {}",
                crate::contexts::embedding::onnx::locate_runtime(cfg.pdf.ort_dylib_path.as_deref())
                    .map_or_else(
                        || "the default search path".to_string(),
                        |p| p.display().to_string()
                    )
            ),
        ),
        Err(e) => line(
            false,
            "onnx runtime",
            &format!(
                "{e} \u{2014} {}",
                crate::contexts::embedding::onnx::RUNTIME_FIX
            ),
        ),
    }
}

#[cfg(not(feature = "onnx"))]
fn runtime_check(_cfg: &Config) -> bool {
    line(
        false,
        "onnx runtime",
        "this build does not include local embedding",
    )
}

fn embed_checks(cfg: &Config, search_is_ready: SearchIsReady) -> Result<bool> {
    let mut all = true;
    if let Err(e) = search_is_ready(cfg) {
        all &= line(false, "local embed", &format!("{e:#}"));
    }
    let embedder = crate::contexts::embedding::for_config(&cfg.embed)?;
    let started = std::time::Instant::now();
    match embedder.embed_documents(&["dimension probe".to_string()]) {
        Err(e) => all &= line(false, "dimensions", &format!("{e:#}")),
        Ok(_) => {
            all &= line(
                true,
                "dimensions",
                &format!(
                    "the endpoint returns at least the {} configured",
                    cfg.embed.dimensions
                ),
            )
        }
    }
    let waited = started.elapsed();
    if waited > PROMPT_EMBED_BUDGET {
        skipped(
            "latency",
            &format!(
                "the first embed took {:.1}s, past the {}s a prompt waits — the endpoint was \
                 probably loading its model; the hook loads it in the background after a timeout",
                waited.as_secs_f64(),
                PROMPT_EMBED_BUDGET.as_secs()
            ),
        );
    }

    if cfg.embed.contextual {
        skipped(
            "agreement",
            "not checked — contextual enrichment prepends a generated summary the \
             pack does not keep, so the embedded text cannot be rebuilt",
        );
        return Ok(all);
    }

    let db = Config::db_path();
    let (Ok(recs), Ok(vecs)) = (
        records::Reader::open(&db),
        vectors::Reader::open(&db, cfg.embed.dimensions),
    ) else {
        return Ok(all
            & line(
                false,
                "agreement",
                "no readable pack with vectors beside the database",
            ));
    };
    let summarized: std::collections::HashSet<String> = match IndexReader::open(
        &db,
        cfg.embed.dimensions,
    )
    .and_then(|store| store.summary_flags())
    {
        Ok(flags) => flags
            .into_iter()
            .filter(|(_, flag)| flag.summarized)
            .map(|(id, _)| id)
            .collect(),
        Err(e) => {
            skipped(
                "agreement",
                &format!("not checked — the index could not be read ({e:#})"),
            );
            return Ok(all);
        }
    };
    let mut passed_over_a_summary = false;
    let found = (0..recs.len()).find_map(|r| {
        let rec = recs.get(r).ok()?;
        if summarized.contains(&rec.doc_id) {
            passed_over_a_summary = true;
            return None;
        }
        vecs.vector(r).ok().map(|v| (r, v, rec))
    });
    let Some((row, stored, rec)) = found else {
        if passed_over_a_summary {
            skipped(
                "agreement",
                "not checked — no row without a document summary has a vector to compare, \
                 and the pack does not keep the summaries",
            );
            return Ok(all);
        }
        return Ok(all & line(false, "agreement", "the pack has no row with a vector"));
    };
    let embedded = Chunk::plain_embed_text(&rec.title, &rec.heading_path, &rec.text);
    let fresh = match embedder.embed_documents(&[embedded]) {
        Ok(v) => v,
        Err(e) => return Ok(all & line(false, "agreement", &format!("{e:#}"))),
    };
    let cos: f32 = stored.iter().zip(&fresh[0]).map(|(a, b)| a * b).sum();
    all &= line(
        cos > 0.98,
        "agreement",
        &format!("cosine {cos:.4} against the vector stored for row {row}"),
    );

    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn below_eight_gib_warns_and_names_the_configured_value() {
        let w = low_memory_warning(4 * GIB, Some(&KeepAlive::from("5m")))
            .expect("must warn under 8 GiB");
        assert!(w.contains("5m"), "{w}");
        assert!(w.contains("[embed] keep_alive"), "{w}");
        assert!(w.contains("~2 s"), "{w}");
    }

    #[test]
    fn eight_gib_or_more_does_not_warn() {
        let default = KeepAlive::from("30m");
        assert!(low_memory_warning(8 * GIB, Some(&default)).is_none());
        assert!(low_memory_warning(16 * GIB, Some(&default)).is_none());
    }

    #[test]
    fn the_summary_line_names_total_memory_and_keep_alive() {
        let s = memory_summary(16 * GIB, Some(&KeepAlive::from("30m")));
        assert!(s.contains("16.0 GiB"), "{s}");
        assert!(s.contains("30m"), "{s}");
    }

    #[test]
    fn a_remote_embedding_backend_is_never_told_about_keep_alive() {
        let mut embed: EmbedConfig = toml::from_str("").unwrap();
        assert!(local_keep_alive(&embed).is_some());
        embed.remote = Some(crate::shared::infrastructure::env_file::RemoteEmbed {
            url: "http://127.0.0.1:1".into(),
            model: "m".into(),
            token: Some("t".into()),
        });
        let keep_alive = local_keep_alive(&embed);
        assert!(keep_alive.is_none());
        let s = memory_summary(4 * GIB, keep_alive);
        assert!(!s.contains("keep_alive"), "{s}");
        assert!(low_memory_warning(4 * GIB, keep_alive).is_none());
    }

    #[test]
    fn an_integer_keep_alive_is_shown_as_written() {
        let embed: EmbedConfig = toml::from_str("keep_alive = 300").unwrap();
        let s = memory_summary(16 * GIB, local_keep_alive(&embed));
        assert!(s.contains("`300`"), "{s}");
    }
}
