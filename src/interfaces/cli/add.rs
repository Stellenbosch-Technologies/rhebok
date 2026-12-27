use crate::contexts::corpus::add_document;
use crate::shared::domain::config::Config;
use anyhow::Result;

#[derive(clap::Args)]
pub struct AddArgs {
    target: String,
}

pub fn run(cfg: &Config, args: AddArgs) -> Result<()> {
    let added = add_document(cfg, &args.target)?;
    print_ambiguous_titles(&added.ambiguous_titles);
    println!("added `{}` ({} chunks)", added.title, added.chunks);
    // `add` writes straight into the live database and never touches
    // the pack, which is only ever built in a shadow directory and
    // published by rename (see `reindex`) — writing it into
    // the live directory here would break that atomicity guarantee.
    // Once retrieval reads the pack instead of the database, this
    // document is invisible to search until the next `rhebok index`.
    // Silence here would be exactly the silent-degradation failure
    // mode this project exists to avoid, so say so on stderr.
    eprintln!(
        "note: `{}` will not be searchable until the next `rhebok index`",
        added.title
    );
    Ok(())
}

/// One summary line naming titles/filename stems shared by more than one
/// document — those wikilinks resolve to nothing (ambiguous fails closed, same
/// as unresolvable). Printed once after the run, not per document: ambiguous
/// keys are bounded by duplicate titles, not corpus size, so a per-document
/// `eprintln!` would be silent 99% of the time and spammy the other 1%.
fn print_ambiguous_titles(ambiguous: &[String]) {
    if !ambiguous.is_empty() {
        println!(
            "ambiguous wikilink targets (unresolved): {}",
            ambiguous.join(", ")
        );
    }
}
