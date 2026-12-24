use super::prompts;
use crate::contexts::agents::{self, claude};
use crate::contexts::embedding::local_model::{files, socket};
use crate::contexts::embedding::source;
use crate::contexts::installation::install_rhebok;
use crate::contexts::installation::{app, install, local, migrate, model, ollama, release};
use crate::shared::domain::config::{self, Config};
use crate::shared::infrastructure::install_paths;
use anyhow::Result;

#[derive(clap::Args)]
pub struct InstallArgs {
    /// Answer yes to every prompt (the model pull)
    #[arg(long)]
    yes: bool,
    /// Print failures only
    #[arg(long)]
    quiet: bool,
    /// Embedding model to use: qwen3 (the default), gemma, an Ollama model name, a model
    /// page on ollama.com or huggingface.co, or the URL of an OpenAI-compatible embedding
    /// server. Asked on a first interactive install
    #[arg(long, value_name = "MODEL")]
    embed_model: Option<String>,
    /// Where embedding runs: ollama (the default), or local, on this computer's CPU with
    /// EmbeddingGemma-2 and no Ollama; local downloads the model (about 1.1 GB) and needs
    /// ONNX Runtime
    #[arg(long, value_name = "BACKEND", value_parser = ["ollama", "local"])]
    embed_backend: Option<String>,
    /// Do not add rhebok's folder to PATH in your shell profile
    #[arg(long)]
    no_modify_path: bool,
}

impl InstallArgs {
    pub fn wants_local_embedding(&self) -> bool {
        self.embed_backend.as_deref() == Some("local")
    }
}

struct ChosenEndpoint {
    url: String,
    model: String,
    dimensions: usize,
    token: Option<String>,
}

pub fn run(cfg: Config, args: InstallArgs) -> Result<()> {
    let InstallArgs {
        yes,
        quiet,
        embed_model,
        embed_backend,
        no_modify_path,
    } = args;
    let asked = embed_model.as_deref().map(source::parse).transpose()?;
    let local = embed_backend.as_deref() == Some("local");
    if local {
        local::check(
            cfg.embed.remote.is_some() || cfg.embed.remote_error.is_some(),
            asked.as_ref(),
            &socket::socket_path(),
            || local::runtime_ready(cfg.pdf.ort_dylib_path.as_deref()),
        )?;
    }
    let mut paths = install_paths::Paths::from_env();
    if no_modify_path {
        paths.shell = None;
    }
    let agent_env = agents::AgentEnv::from_env();
    let migration = migrate::migrate(
        &paths,
        &Config::config_path(),
        &claude::ClaudeCli::from_env(),
        &agent_env,
        &migrate::Crontab::system(),
    )?;
    let mut migration = migration;
    migration.warnings.extend(migrate::legacy_env_warnings(
        std::env::vars().map(|(k, _)| k),
    ));
    let cfg = if migration.migrated() {
        Config::load()
    } else {
        cfg
    };
    let first_install = !Config::config_path().is_file();
    let interactive = !yes && !quiet && std::io::IsTerminal::is_terminal(&std::io::stdin());
    let remote = cfg.embed.remote.is_some() || cfg.embed.remote_error.is_some();
    let source = match asked {
        _ if local => None,
        Some(source) => Some(source),
        None if !remote && !yes && !quiet && first_install => {
            Some(prompts::choose_embedding_model())
        }
        None => None,
    };
    use crate::contexts::embedding::source::ModelSource;
    let mut embed = None;
    let mut custom_ollama = None;
    let mut endpoint = None;
    match source {
        Some(ModelSource::Endpoint(url)) => {
            endpoint = Some(connect_endpoint(&url, interactive)?);
        }
        Some(other) if remote => {
            migration.warnings.push(format!(
                "a remote embedding endpoint is configured, so {} was ignored; \
                 --embed-model with an Ollama model only chooses the model Ollama serves",
                other.describe()
            ));
        }
        Some(ModelSource::Preset(choice)) => embed = Some(choice),
        Some(ModelSource::Ollama(model)) => custom_ollama = Some(model),
        None => {}
    }
    let cfg = if endpoint.is_some() {
        Config::load()
    } else {
        cfg
    };
    let fetched = if local {
        Some(local::fetch_model(
            files::HF_BASE,
            &files::model_dir(),
            &files::FILES,
            &mut std::io::stderr(),
        )?)
    } else {
        None
    };
    let mut model_cfg = cfg.clone();
    if embed_backend.is_some() {
        model_cfg.embed.backend = if local {
            config::EmbedBackend::Local
        } else {
            config::EmbedBackend::Ollama
        };
    }
    if let Some(choice) = embed {
        model_cfg.embed.model = choice.model.to_string();
    }
    if let Some(model) = &custom_ollama {
        model_cfg.embed.model = model.clone();
    }
    let opts = install::InstallOpts {
        exe: std::env::current_exe()?,
        version: env!("CARGO_PKG_VERSION").to_string(),
        config_path: Config::config_path(),
        claude: claude::ClaudeCli::from_env(),
        yes,
        quiet,
        ollama_url: cfg.embed.ollama_url.clone(),
        models: ollama::ollama_models(&model_cfg),
        embed,
        embed_backend: match embed_backend.as_deref() {
            Some("local") => Some(config::EmbedBackend::Local),
            Some(_) => Some(config::EmbedBackend::Ollama),
            None => None,
        },
        confirm: prompts::confirm,
        pull: ollama::pull,
        app: cfg!(target_os = "macos").then(|| app::AppOpts {
            target: env!("RHEBOK_TARGET").to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            exe: std::env::current_exe().unwrap_or_default(),
            download: app::RELEASE_BUILD.then(|| app::Download {
                api: release::api_base(),
                token: release::token(),
            }),
        }),
    };
    let mut report = install_rhebok(&paths, &opts)?;
    report.lines.extend(fetched);
    if let Some(model) = &custom_ollama {
        match crate::contexts::embedding::probe::ollama_dimensions(&cfg.embed.ollama_url, model) {
            Ok(dimensions) => model::apply_custom(
                &opts.config_path,
                model,
                dimensions,
                first_install,
                model::measure_gates,
                &mut report,
            ),
            Err(e) => report.warnings.push(format!(
                "{e:#}. rhebok still embeds with {}; once `ollama pull {model}` works, \
                 run `rhebok install --embed-model {model}`",
                Config::load_from(&opts.config_path).embed.model
            )),
        }
    }
    if let Some(ep) = &endpoint {
        report.lines.push(format!(
            "endpoint: {} serves {}, {}",
            ep.url,
            ep.model,
            if ep.token.is_some() {
                "with a token"
            } else {
                "with no token"
            }
        ));
        model::apply_custom(
            &opts.config_path,
            &ep.model,
            ep.dimensions,
            first_install,
            model::measure_gates,
            &mut report,
        );
    }
    let offered = agents::offer_after_install(&agent_env, yes, quiet, prompts::confirm);
    if !quiet {
        for l in migration
            .lines
            .iter()
            .chain(&report.lines)
            .chain(&offered.lines)
        {
            println!("{l}");
        }
    }
    let warnings: Vec<&String> = migration
        .warnings
        .iter()
        .chain(&report.warnings)
        .chain(&offered.warnings)
        .collect();
    for w in &warnings {
        eprintln!("! {w}");
    }
    if !quiet {
        println!("{}", install::next_steps(&opts.config_path, warnings.len()));
    }
    Ok(())
}

fn connect_endpoint(url: &str, interactive: bool) -> Result<ChosenEndpoint> {
    use crate::contexts::embedding::probe;
    use crate::shared::infrastructure::env_file::{MODEL_VAR, TOKEN_VAR};
    let from_env = |key: &str| std::env::var(key).ok().filter(|v| !v.trim().is_empty());
    let token = if interactive {
        prompts::read_secret(&format!(
            "token for {url} (press Enter if it needs none; it is not shown)"
        ))
    } else {
        from_env(TOKEN_VAR)
    };
    let listed = probe::endpoint_models(url, token.as_deref());
    let model = if interactive {
        let names = listed.as_ref().cloned().unwrap_or_default();
        match &listed {
            Ok(names) if !names.is_empty() => {
                eprintln!("? which model at {url} should rhebok embed with?");
                for (i, m) in names.iter().enumerate() {
                    eprintln!("  {}) {m}", i + 1);
                }
                eprint!("  choose{} ", if names.len() == 1 { " [1]" } else { "" });
            }
            Ok(_) => eprint!("? {url} lists no models; type the model name: "),
            Err(e) => {
                eprint!("? could not list the models at {url} ({e:#}); type the model name: ")
            }
        }
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        model::pick_model(&names, &line)
            .ok_or_else(|| anyhow::anyhow!("no model was chosen for {url}"))?
    } else {
        match (from_env(MODEL_VAR), &listed) {
            (Some(m), _) => m,
            (None, Ok(names)) if names.len() == 1 => names[0].clone(),
            (None, Ok(names)) => anyhow::bail!(
                "{url} serves {} models; set {MODEL_VAR} to the one to embed with: {}",
                names.len(),
                names.join(", ")
            ),
            (None, Err(e)) => anyhow::bail!("{e:#}; set {MODEL_VAR} to the model to embed with"),
        }
    };
    let dimensions = probe::endpoint_dimensions(url, &model, token.as_deref())?;
    model::write_endpoint(&Config::config_path(), url, &model, token.as_deref())?;
    Ok(ChosenEndpoint {
        url: url.to_string(),
        model,
        dimensions,
        token,
    })
}
