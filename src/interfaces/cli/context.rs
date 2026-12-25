use crate::contexts::retrieval;
use crate::shared::domain::config::Config;
use anyhow::Result;

#[derive(clap::Args)]
pub struct ContextArgs {
    #[arg(long)]
    json: bool,
    /// Answer as the prehook mod's fallback: search only when `[prehook] injector` is `mod`
    #[arg(long)]
    prehook: bool,
    /// The Claude Code session id the prehook is injecting for
    #[arg(long, requires = "prehook")]
    session: Option<String>,
    /// The directory the prompt was written in, which selects the project (default: this one)
    #[arg(long)]
    cwd: Option<std::path::PathBuf>,
}

pub fn run(cfg: &Config, args: ContextArgs) -> Result<()> {
    let ContextArgs {
        json,
        prehook,
        session,
        cwd,
    } = args;
    let cwd = cwd.or_else(|| std::env::current_dir().ok());
    let mut prompt = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut prompt)?;
    let context = if prehook {
        retrieval::provide_context_for_prehook(
            &prompt,
            cwd.as_deref(),
            session.as_deref(),
            |profile| retrieval::configured_for_prompt_hook(cfg, profile),
        )
    } else {
        retrieval::provide_context(cfg, &prompt, cwd.as_deref())
    };
    if json {
        println!("{}", context.to_json());
    } else {
        for note in &context.notes {
            eprintln!("{note}");
        }
        if let Some(block) = &context.block {
            println!("{block}");
        }
    }
    Ok(())
}
