use crate::contexts::retrieval;
use crate::contexts::retrieval::budget::{
    escape_reserved_tags, one_line, quote_lines, superseded_label, CONTEXT_PREAMBLE,
};
use crate::shared::domain::config::{Config, Surface};
use crate::shared::domain::hit::Hit;
use anyhow::Result;

#[derive(clap::Args)]
pub struct SearchArgs {
    query: Vec<String>,
    #[arg(long)]
    quality: Option<u8>,
    #[arg(long)]
    json: bool,
}

pub fn run(cfg: &Config, args: SearchArgs) -> Result<()> {
    let SearchArgs {
        query,
        quality,
        json,
    } = args;
    let q = query.join(" ");
    let profile = quality
        .map(|t| cfg.tier(t))
        .unwrap_or_else(|| cfg.profile_for(Surface::Mcp));
    // A search that cannot reach the index prints nothing on stdout —
    // stdout is the result channel and `--json` must stay parseable —
    // but it SAYS SO on stderr and exits 0.
    //
    // This swallowed every error silently, which made the one command a
    // user reaches for to ask "why didn't the hook inject X" answer
    // "nothing found" when the real answer was a refused pack. An
    // end-to-end test caught it: corrupting the pack's analyzer
    // produced an empty result and no message, which is exactly the
    // shape of an honest no-match.
    //
    // `search_with_report` rather than `search`, for the same reason: a
    // stage that did not run is said on stderr, because this is the command
    // whose whole purpose is answering "why didn't the hook inject X".
    let hits = match retrieval::ready_for_cli(cfg)
        .and_then(|()| retrieval::retrieve_for_terminal(cfg, &profile))
        .and_then(|r| r.search_with_report(&q, &profile))
    {
        Ok((hits, report)) => {
            // The DEADLINE degradation, and this command is the one
            // that most needs it. `hook::run_prompt` has printed this
            // since it was written; `rhebok search` did not, and the
            // asymmetry was backwards: the hook's user sees a prompt
            // that quietly lacked a document, while THIS command's
            // whole purpose (see the comment above) is answering "why
            // didn't the hook inject X". A silent stage skip here made
            // the diagnostic tool hide the diagnosis.
            //
            // Measured on the live index, tier 1, one query over 14
            // runs: the single run that took 384ms — past the 220ms
            // budget — returned a result set missing a document the
            // other 13 all found, with nothing printed. It reads as
            // run-to-run nondeterminism in retrieval, which is the
            // wrong place to go looking.
            if report.degraded {
                eprintln!(
                    "rhebok: retrieval degraded — budget {}ms exceeded, ran only [{}]",
                    profile.budget_ms,
                    report.stages_run.join("+")
                );
            }
            // See `StageReport::vectors_unavailable`.
            if let Some(reason) = &report.vectors_unavailable {
                eprintln!(
                    "rhebok: retrieval degraded — vectors unavailable, ran bm25-only ({reason})"
                );
            }
            if let Some(reason) = &report.memory_unavailable {
                eprintln!("rhebok: memory unavailable — {reason}; run `rhebok memory rebuild`");
            }
            if let Some(reason) = &report.rerank_unavailable {
                eprintln!("rhebok: reranker unavailable, kept the usual order — {reason}");
            }
            hits
        }
        Err(e) => {
            eprintln!("rhebok: search unavailable — {e:#}");
            Vec::new()
        }
    };

    if json {
        let results: Vec<serde_json::Value> = hits
            .iter()
            .map(|h| {
                serde_json::json!({
                    "uri": escape_reserved_tags(&h.uri),
                    "title": escape_reserved_tags(&h.title),
                    "heading": escape_reserved_tags(&h.heading_path),
                    "page": h.page_no,
                    // Both, explicitly named. `relevance` is the [0,1]
                    // cosine a human or a model can interpret; `score`
                    // only orders. Emitting `score` alone under that name
                    // made every result at tier 3 read as 1.000.
                    "relevance": h.relevance, "score": h.score,
                    "superseded": h.is_superseded(),
                    "superseded_by": h.superseded_by.as_ref().map(|s| serde_json::json!({
                        "title": escape_reserved_tags(&s.title),
                        "uri": escape_reserved_tags(&s.uri),
                    })),
                    "text": escape_reserved_tags(&h.text),
                })
            })
            .collect();
        println!("{}", serde_json::json!({ "results": results }));
    } else if hits.is_empty() {
        println!("no results");
    } else {
        print!("{CONTEXT_PREAMBLE}");
        let styled = {
            use std::io::IsTerminal;
            std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none()
        };
        for h in &hits {
            // `relevance`, not `score`: CLI search runs at the MCP tier,
            // which reranks, and a reranked `score` is 1.0 or 0.0 — so
            // every hit printed as (1.000), including irrelevant ones.
            println!("{}", escape_reserved_tags(&render_hit(h, styled)));
        }
    }
    Ok(())
}

fn render_hit(h: &Hit, styled: bool) -> String {
    let title = one_line(&h.title);
    let mut entry = if styled {
        format!("\n\x1b[1m{title}\x1b[0m  ({:.3})\n", h.relevance)
    } else {
        format!("\n{title}  ({:.3})\n", h.relevance)
    };
    let label = superseded_label(h).unwrap_or_default();
    for line in [&h.heading_path, &h.uri, &label] {
        if line.is_empty() {
            continue;
        }
        entry.push_str(&if styled {
            format!("  \x1b[2m{}\x1b[0m\n", one_line(line))
        } else {
            format!("  {}\n", one_line(line))
        });
    }
    let excerpt: String = h.text.chars().take(300).collect();
    entry.push_str(&quote_lines(&excerpt));
    entry
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::domain::hit_builder::HitBuilder;

    fn hit() -> Hit {
        HitBuilder::new("c1")
            .uri("notes/setup.md")
            .title("Setup")
            .heading("Notes / Setup")
            .text("the body of the note")
            .score(0.5)
            .relevance(0.812)
            .build()
    }

    #[test]
    fn a_styled_hit_frames_title_and_metadata_with_escapes() {
        let out = render_hit(&hit(), true);
        assert!(out.starts_with("\n\x1b[1mSetup\x1b[0m  (0.812)\n"));
        assert!(out.contains("  \x1b[2mNotes / Setup\x1b[0m\n"));
        assert!(out.contains("  \x1b[2mnotes/setup.md\x1b[0m\n"));
    }

    #[test]
    fn a_plain_hit_carries_no_escape_byte() {
        let out = render_hit(&hit(), false);
        assert!(!out.contains('\x1b'));
        assert!(out.starts_with("\nSetup  (0.812)\n"));
        assert!(out.contains("  Notes / Setup\n  notes/setup.md\n"));
    }

    #[test]
    fn an_empty_heading_is_skipped_in_both_styles() {
        let mut h = hit();
        h.heading_path = String::new();
        for styled in [true, false] {
            let out = render_hit(&h, styled);
            assert_eq!(out.matches("notes/setup.md").count(), 1);
        }
    }
}
