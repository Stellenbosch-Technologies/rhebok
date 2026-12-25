use crate::contexts::corpus::loaders::transcript;
use crate::contexts::evaluation::audit;
use anyhow::Result;

#[derive(clap::Args)]
pub struct AuditInjectionsArgs {
    /// Claude Code's transcript root. Defaults to ~/.claude/projects.
    #[arg(long)]
    root: Option<std::path::PathBuf>,
}

pub fn run(args: AuditInjectionsArgs) -> Result<()> {
    let AuditInjectionsArgs { root } = args;
    let root = root.unwrap_or_else(transcript::TranscriptLoader::default_root);
    let a = audit::audit(&root)?;
    if a.injections == 0 {
        println!("no injections found under {}", root.display());
        println!("(the hook writes its block into the session transcript; if you have");
        println!(" never run a prompt with the hook installed, this is expected)");
        return Ok(());
    }
    println!("injections:  {}", a.injections);
    println!("entries:     {}", a.entries);
    for (scheme, n) in &a.by_scheme {
        let label = if scheme == "file" {
            "vault note"
        } else if scheme == "claude-session" {
            "transcript"
        } else if scheme == "codex-session" {
            "codex session"
        } else {
            scheme
        };
        println!(
            "  {label:<12} {n:>6}  ({:.1}%)",
            100.0 * *n as f64 / a.entries.max(1) as f64
        );
    }
    println!(
        "injections with no vault note: {} ({:.0}%)",
        a.injections_with_no_note,
        100.0 * a.injections_with_no_note as f64 / a.injections as f64
    );
    let mut b = a.body_bytes.clone();
    b.sort_unstable();
    if !b.is_empty() {
        let q = |p: f64| b[((b.len() - 1) as f64 * p) as usize];
        println!(
            "body bytes:  p25 {}  p50 {}  p90 {}",
            q(0.25),
            q(0.50),
            q(0.90)
        );
    }
    Ok(())
}
