use crate::contexts::agents::{self, claude_desktop};
use crate::contexts::settings::change_settings;
use crate::contexts::{corpus, projects};
use crate::shared::domain::config::Config;
use crate::shared::domain::config_patch;
use crate::shared::infrastructure::project_trust::trust_store_path;
use anyhow::Result;
use clap::Subcommand;

#[derive(Subcommand)]
pub enum ProjectCmd {
    /// Every project in config.toml, with its roots
    List,
    /// Which project a directory belongs to, and why
    Show {
        /// The directory to resolve (default: this one)
        #[arg(long)]
        cwd: Option<std::path::PathBuf>,
    },
    /// Trust a repository's .rhebok/project.toml as it is now; any later edit untrusts it
    Trust {
        /// The repository directory, or the project file itself
        path: std::path::PathBuf,
    },
    /// Every project and slice a document is in or out of, and the rule that decided it
    Explain {
        /// A URI from search results, or a file path
        target: String,
    },
    /// Rebuild the index's project scopes from the current rules, without reindexing
    Rescope,
    /// Write a project or `<project>:<slice>` as a standalone, read-only pack others can mount
    Export {
        /// The project, or `<project>:<slice>`
        name: String,
        /// An empty directory to write the slice into
        #[arg(long)]
        out: std::path::PathBuf,
        /// Also export session transcripts (left out by default: they hold whatever was said)
        #[arg(long)]
        include_transcripts: bool,
        /// List what would be exported and write nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Make an exported slice importable by name; it is searched read-only, never changed
    Mount {
        /// The exported slice's directory
        dir: std::path::PathBuf,
        /// The name projects import it by (default: the name it was exported under)
        #[arg(long = "as")]
        name: Option<String>,
    },
    /// Forget a mount; the slice's files are left where they are
    Unmount { name: String },
    /// Print the instructions for a Claude Desktop Chat Project that should draw on this project
    Instructions { name: String },
}

pub fn run(cfg: &Config, what: ProjectCmd) -> Result<()> {
    match what {
        ProjectCmd::List => list(cfg),
        ProjectCmd::Show { cwd } => show(cfg, cwd),
        ProjectCmd::Trust { path } => trust(cfg, path),
        ProjectCmd::Explain { target } => explain(cfg, target),
        ProjectCmd::Export {
            name,
            out,
            include_transcripts,
            dry_run,
        } => export(cfg, name, out, include_transcripts, dry_run),
        ProjectCmd::Mount { dir, name } => mount(cfg, dir, name),
        ProjectCmd::Unmount { name } => unmount(name),
        ProjectCmd::Instructions { name } => instructions(cfg, name),
        ProjectCmd::Rescope => rescope(cfg),
    }
}

fn list(cfg: &Config) -> Result<()> {
    if cfg.projects.is_empty() {
        println!("no projects in {}", Config::config_path().display());
    }
    for (name, project) in &cfg.projects {
        let roots: Vec<String> = project
            .roots
            .iter()
            .map(|r| r.display().to_string())
            .collect();
        println!("{name}: {}", roots.join(", "));
    }
    Ok(())
}

fn show(cfg: &Config, cwd: Option<std::path::PathBuf>) -> Result<()> {
    let cwd = cwd
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default();
    let resolution = projects::resolve(cfg, &cwd);
    print!("{}", projects::describe(&resolution, &cwd));
    if let Some(project) = &resolution.project {
        for line in projects::import_lines(cfg, project) {
            println!("{line}");
        }
    }
    Ok(())
}

fn trust(cfg: &Config, path: std::path::PathBuf) -> Result<()> {
    let file = projects::trust_in(&trust_store_path(), &path)?;
    println!(
        "trusted {}; editing it untrusts it until you run this again",
        file.display()
    );
    match corpus::rescope(cfg) {
        Ok(_) => println!("project scopes rebuilt"),
        Err(e) => eprintln!("rhebok: scopes not rebuilt yet ({e:#}); run `rhebok project rescope`"),
    }
    Ok(())
}

fn explain(cfg: &Config, target: String) -> Result<()> {
    print!("{}", projects::explain(cfg, &target)?);
    Ok(())
}

fn export(
    cfg: &Config,
    name: String,
    out: std::path::PathBuf,
    include_transcripts: bool,
    dry_run: bool,
) -> Result<()> {
    if dry_run {
        let (_, plan) = projects::plan_export(cfg, &name, include_transcripts)?;
        println!(
            "would export {} chunk(s) from {} document(s):",
            plan.rows.len(),
            plan.documents.len()
        );
        for uri in &plan.documents {
            println!("  {uri}");
        }
        if plan.transcripts_left_out > 0 {
            println!(
                "left out {} session transcript(s); --include-transcripts adds them",
                plan.transcripts_left_out
            );
        }
    } else {
        let plan = projects::export(cfg, &name, &out, include_transcripts)?;
        println!(
            "exported {} chunk(s) from {} document(s) to {}",
            plan.rows.len(),
            plan.documents.len(),
            out.display()
        );
        if plan.transcripts_left_out > 0 {
            println!(
                "left out {} session transcript(s); --include-transcripts adds them",
                plan.transcripts_left_out
            );
        }
    }
    Ok(())
}

fn mount(cfg: &Config, dir: std::path::PathBuf, name: Option<String>) -> Result<()> {
    let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
    let slice = projects::read_slice(&dir)?;
    projects::open_mount(cfg, &dir)?;
    let name = name.unwrap_or(slice.name);
    let path = Config::config_path();
    let patch = config_patch::Patch {
        set: vec![(
            format!("mounts.{name}.path"),
            toml_edit::value(dir.display().to_string()),
        )],
        unset: Vec::new(),
    };
    change_settings(&path, None, &patch)?;
    println!(
        "mounted {} as `{name}` ({} documents); a project imports it with `imports = [\"{name}\"]`",
        dir.display(),
        slice.documents
    );
    Ok(())
}

fn unmount(name: String) -> Result<()> {
    let path = Config::config_path();
    let patch = config_patch::Patch {
        set: Vec::new(),
        unset: vec![format!("mounts.{name}")],
    };
    change_settings(&path, None, &patch)?;
    println!("unmounted `{name}`");
    Ok(())
}

fn instructions(cfg: &Config, name: String) -> Result<()> {
    let text = projects::chat_instructions(cfg, &name)?;
    let env = agents::AgentEnv::from_env();
    if claude_desktop::ClaudeDesktop::rhebok_status(&env) != agents::Status::Connected {
        eprintln!(
            "rhebok: Claude Desktop does not have rhebok connected yet, so these \
             instructions would call a tool it cannot see; run \
             `rhebok connect claude-desktop` and restart Claude Desktop"
        );
    }
    eprintln!("Paste the text below into the Chat Project's instructions in Claude Desktop:\n");
    print!("{text}");
    Ok(())
}

fn rescope(cfg: &Config) -> Result<()> {
    let started = std::time::Instant::now();
    let n = corpus::rescope(cfg)?;
    println!(
        "rebuilt {n} project scope(s) in {} ms",
        started.elapsed().as_millis()
    );
    Ok(())
}
