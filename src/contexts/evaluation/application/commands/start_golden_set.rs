use crate::contexts::evaluation::bench::MIN_NEGATIVE_CASES;
use crate::contexts::evaluation::domain::golden_check::CorpusView;
use crate::contexts::evaluation::domain::starter_set::{choose_seeds, starter_toml, SEED_CASES};
use crate::contexts::evaluation::infrastructure::corpus_view::{corpus_view, init_path};
use crate::contexts::evaluation::infrastructure::golden_file::write_golden_set;
use crate::shared::domain::config::Config;
use anyhow::Result;

pub fn init(cfg: &Config, force: bool) -> Result<()> {
    let path = init_path();
    if path.exists() && !force {
        anyhow::bail!(
            "`{p}` already exists — refusing to overwrite it.\n\n\
             That file may be the only copy of hours of work, and a golden set is not\n\
             reproducible: it is your questions about your documents. Move it aside, or\n\
             pass `--force` if you are certain.",
            p = path.display()
        );
    }

    let corpus = corpus_view(cfg);
    let seeds = match &corpus {
        CorpusView::Enumerated(docs) => choose_seeds(docs, SEED_CASES),
        CorpusView::Unavailable { reason } => {
            // Loud, and the file still gets written — with a section saying
            // exactly this instead of seeded cases. A starter file with no real
            // uris is close to useless, so the failure must not be a footnote.
            eprintln!(
                "rhebok: the index could not be read, so no real document uris could be\n\
                 seeded into the starter file: {reason}\n\
                 Run `rhebok index`, then `rhebok golden init --force`."
            );
            Vec::new()
        }
    };

    write_golden_set(&path, &starter_toml(&seeds))?;

    println!("wrote {}", path.display());
    println!(
        "  {} document(s) seeded from your index, spread across it by uri",
        seeds.len()
    );
    println!("  {MIN_NEGATIVE_CASES} negative-case stubs");
    println!();
    println!(
        "Every case is COMMENTED OUT, so this file parses to zero cases and `rhebok bench`\n\
         will refuse it until you fill some in. That is on purpose: a case with an empty\n\
         query still gets scored, and whatever it scores is a fabricated result sitting\n\
         inside a real recall number."
    );
    println!();
    println!("Next: edit it, then `rhebok golden check`.");
    Ok(())
}
