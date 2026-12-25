use crate::contexts::installation::update_rhebok;
use crate::contexts::installation::{release, update};
use crate::shared::infrastructure::install_paths;
use anyhow::Result;

#[derive(clap::Args)]
pub struct UpdateArgs {
    /// Only report whether a newer version exists
    #[arg(long)]
    check: bool,
    /// Accepted for scripts; the update never prompts
    #[arg(long)]
    yes: bool,
    /// Print failures only
    #[arg(long)]
    quiet: bool,
}

pub fn run(args: UpdateArgs) -> Result<()> {
    let UpdateArgs {
        check,
        yes: _,
        quiet,
    } = args;
    let opts = update::UpdateOpts {
        paths: install_paths::Paths::from_env(),
        installed: env!("CARGO_PKG_VERSION").to_string(),
        api: release::api_base(),
        token: release::token(),
        target: env!("RHEBOK_TARGET").to_string(),
        check_only: check,
    };
    match update_rhebok(&opts)? {
        update::Outcome::CheckOnly(c) => {
            if !quiet {
                if c.no_release_published() {
                    println!(
                        "installed {}; {}",
                        c.installed,
                        update::NO_RELEASE_PUBLISHED
                    );
                } else {
                    match c.available() {
                        Some(v) => println!(
                            "installed {}, latest {v} — run `rhebok update`",
                            c.installed
                        ),
                        None => println!(
                            "installed {}, latest {} — up to date",
                            c.installed,
                            c.latest.as_deref().unwrap_or("?")
                        ),
                    }
                }
            }
        }
        update::Outcome::NoReleasePublished(v) => {
            if !quiet {
                println!("rhebok {v}: {}", update::NO_RELEASE_PUBLISHED);
            }
        }
        update::Outcome::UpToDate(v) => {
            if !quiet {
                println!("rhebok {v} is up to date");
            }
        }
        update::Outcome::Updated { from, to } => {
            println!("updated {from} -> {to}; restart Claude Code so the new version loads");
        }
    }
    Ok(())
}
