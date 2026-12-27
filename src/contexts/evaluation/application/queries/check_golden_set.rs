use crate::contexts::evaluation::bench::golden_path;
use crate::contexts::evaluation::domain::golden_check::{check_cases, fatal_errors, load_cases};
use crate::contexts::evaluation::infrastructure::corpus_view::corpus_view;
use crate::contexts::evaluation::infrastructure::golden_file::read_golden_set_to_check;
use crate::shared::domain::config::Config;
use anyhow::{Context, Result};

pub fn check(cfg: &Config) -> Result<()> {
    let path = golden_path();
    let text = read_golden_set_to_check(&path)?;
    let (cases, unvalidated) = load_cases(&text)
        .with_context(|| format!("could not parse `{}` as TOML", path.display()))?;

    let corpus = corpus_view(cfg);
    let report = check_cases(&cases, &corpus);

    println!("golden set: {}", path.display());
    println!(
        "cases:      {} ({} answer, {} negative)",
        report.cases,
        report.cases - report.negatives,
        report.negatives
    );
    match report.corpus_documents {
        Some(n) => println!("corpus:     {n} documents"),
        None => println!("corpus:     could not be enumerated"),
    }
    println!();
    if let Some(msg) = &unvalidated {
        // The shipped parser refused this file. `bench` will refuse it too, and
        // with this exact text — said here so the two commands cannot disagree
        // about whether the set is usable.
        println!("`rhebok bench` will refuse this file. `parse_golden` says:\n  {msg}\n");
    }
    // A zero-case file used to get a paragraph here explaining the benign
    // cause. It is now a SKIPPED entry inside the report, so it prints above
    // the summary that contradicts it, names the two non-benign causes as well,
    // and can be tested.
    println!("{}", report.render());

    if let Some(n) = fatal_errors(&report, unvalidated.as_deref()) {
        anyhow::bail!("`{}` has {n} error(s) — see above", path.display());
    }
    Ok(())
}
