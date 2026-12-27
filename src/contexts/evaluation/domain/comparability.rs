use crate::contexts::evaluation::domain::bench_report::{BenchReport, Provenance};

/// One thing that moved between two runs.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    GoldenSet {
        before: String,
        after: String,
    },
    Cases {
        before: usize,
        after: usize,
    },
    Documents {
        before: i64,
        after: i64,
    },
    Chunks {
        before: i64,
        after: i64,
    },
    Memories {
        before: usize,
        after: usize,
    },
    /// One of the two runs could not count its corpus, so the corpus cannot be
    /// shown to have held still. Not the same as "it changed", and treated the
    /// same way on purpose: an unverifiable corpus is not a comparable one.
    CorpusUnknown,
    Project {
        before: Option<String>,
        after: Option<String>,
    },
    GraphAblation {
        before: bool,
        after: bool,
    },
    Footprint {
        before: bool,
        after: bool,
    },
}

impl Change {
    /// One line of the warning, carrying the direction of the move.
    pub fn line(&self) -> String {
        match self {
            Change::GoldenSet { before, after } => format!(
                "golden set        sha {} -> sha {}",
                short_sha(before),
                short_sha(after)
            ),
            Change::Cases { before, after } => {
                format!("golden cases      {before} -> {after}")
            }
            Change::Documents { before, after } => {
                format!("corpus documents  {before} -> {after}")
            }
            Change::Chunks { before, after } => {
                format!("corpus chunks     {before} -> {after}")
            }
            Change::Memories { before, after } => {
                format!("memory count      {before} -> {after}")
            }
            Change::CorpusUnknown => {
                "corpus size       unknown for one of the two runs — the store could not be counted"
                    .to_string()
            }
            Change::GraphAblation { before, after } => {
                format!("--no-graph        {before} -> {after}")
            }
            Change::Footprint { before, after } => {
                format!("--keep-footprint  {before} -> {after}")
            }
            Change::Project { before, after } => format!(
                "--project         {} -> {}",
                before.as_deref().unwrap_or("none"),
                after.as_deref().unwrap_or("none")
            ),
        }
    }
}

fn short_sha(s: &str) -> &str {
    let n = s.len().min(12);
    &s[..n]
}

/// Whether this run's numbers may be set beside the previous run's.
#[derive(Debug, Clone, PartialEq)]
pub enum Comparability {
    /// No previous report on this machine. Nothing to compare, nothing to warn.
    NoPrevious,
    /// A previous report exists but predates provenance being recorded.
    PreviousProvenanceUnknown,
    /// Same golden set, same case count, same corpus.
    Comparable,
    /// At least one of the three moved. Never empty.
    NotComparable(Vec<Change>),
}

impl Comparability {
    /// The warning, or `None` when there is nothing to warn about.
    ///
    /// Written to survive being pasted somewhere with none of the surrounding
    /// output — a commit message, an issue, a chat. So it names the tool, says
    /// what moved and in which direction, and explicitly forecloses the reading
    /// it exists to prevent: that the gap between two recall figures across
    /// this boundary is a win or a regression. It quotes no recall figure OF
    /// THIS RUN at all, so the block cannot itself be mistaken for a result.
    pub fn warning(&self) -> Option<String> {
        match self {
            Comparability::NoPrevious | Comparability::Comparable => None,
            Comparability::PreviousProvenanceUnknown => Some(
                "rhebok bench: COMPARABILITY WITH THE PREVIOUS RUN IS UNKNOWN.\n\
                 The previous bench-latest.json on this machine was written before rhebok\n\
                 bench recorded what it measured against, so the golden set and the corpus\n\
                 size behind those numbers are not known. Any difference between the two\n\
                 runs' recall figures is unexplained, not evidence about retrieval quality\n\
                 in either direction. This run recorded its own provenance, so the next one\n\
                 can be checked."
                    .to_string(),
            ),
            Comparability::NotComparable(changes) => {
                let mut s = String::from(
                    "rhebok bench: NOT COMPARABLE WITH THE PREVIOUS RUN ON THIS MACHINE.\n\
                     recall@5 is scored against a fixed golden set over a corpus that moves,\n\
                     so two runs measure the same thing only when both held still. These did\n\
                     not, between the previous run and this one:\n",
                );
                for c in changes {
                    s.push_str("  ");
                    s.push_str(&c.line());
                    s.push('\n');
                }
                s.push_str(
                    "A difference between the two runs' recall figures is therefore not\n\
                     evidence about retrieval quality, in either direction. recall@5 moves\n\
                     whenever either side of the measurement moves, with no code change at\n\
                     all: with the golden set held fixed and only the corpus growing,\n\
                     exhaustive read 0.89 at 599 documents, 0.86 at 604, and 0.88 at 635\n\
                     across one day. To compare two builds, run each against the same corpus\n\
                     and the same golden set.",
                );
                Some(s)
            }
        }
    }
}

/// Compare this run's provenance against the previous report's.
///
/// Documents and chunks are checked SEPARATELY rather than as one "corpus"
/// value. They move independently — a re-chunking changes the chunk count with
/// the document count fixed — and either one moving is enough to make recall@5
/// drift.
pub fn comparability(previous: Option<&BenchReport>, current: &Provenance) -> Comparability {
    let Some(previous) = previous else {
        return Comparability::NoPrevious;
    };
    let Some(prev) = previous.provenance.as_ref() else {
        return Comparability::PreviousProvenanceUnknown;
    };

    let mut changes = Vec::new();
    if prev.golden_sha256 != current.golden_sha256 {
        changes.push(Change::GoldenSet {
            before: prev.golden_sha256.clone(),
            after: current.golden_sha256.clone(),
        });
    }
    if prev.cases != current.cases {
        changes.push(Change::Cases {
            before: prev.cases,
            after: current.cases,
        });
    }
    if let (Some(before), Some(after)) = (prev.documents, current.documents) {
        if before != after {
            changes.push(Change::Documents { before, after });
        }
    }
    if let (Some(before), Some(after)) = (prev.chunks, current.chunks) {
        if before != after {
            changes.push(Change::Chunks { before, after });
        }
    }
    if let (Some(before), Some(after)) = (prev.memories, current.memories) {
        if before != after {
            changes.push(Change::Memories { before, after });
        }
    }
    let before = prev.no_graph.unwrap_or(false);
    let after = current.no_graph.unwrap_or(false);
    if before != after {
        changes.push(Change::GraphAblation { before, after });
    }
    let before = prev.keep_footprint.unwrap_or(true);
    let after = current.keep_footprint.unwrap_or(true);
    if before != after {
        changes.push(Change::Footprint { before, after });
    }
    if prev.project != current.project {
        changes.push(Change::Project {
            before: prev.project.clone(),
            after: current.project.clone(),
        });
    }
    // An uncountable corpus on either side is reported once, after the counts
    // that WERE readable, so a run that knows its document count and not its
    // chunk count still shows the document move.
    if prev.documents.is_none()
        || current.documents.is_none()
        || prev.chunks.is_none()
        || current.chunks.is_none()
    {
        changes.push(Change::CorpusUnknown);
    }

    if changes.is_empty() {
        Comparability::Comparable
    } else {
        Comparability::NotComparable(changes)
    }
}
