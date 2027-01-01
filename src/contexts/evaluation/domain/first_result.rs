use serde::{Deserialize, Serialize};

const TOP: usize = 5;
const FOLDERS_APART: usize = 2;
const OVERVIEW_NAMES: [&str; 4] = ["readme", "index", "_index", "overview"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FirstResult {
    Answer,
    SameFolder,
    Above,
    Below,
    Elsewhere,
    Transcript,
    Memory,
    Nothing,
}

impl FirstResult {
    fn label(self) -> &'static str {
        match self {
            FirstResult::Answer => "the answer",
            FirstResult::SameFolder => "same folder",
            FirstResult::Above => "overview or folder above",
            FirstResult::Below => "folder below",
            FirstResult::Elsewhere => "elsewhere",
            FirstResult::Transcript => "session transcript",
            FirstResult::Memory => "saved memory",
            FirstResult::Nothing => "nothing returned",
        }
    }

    fn can_come_from_the_index(self) -> bool {
        !matches!(self, FirstResult::Memory | FirstResult::Nothing)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FirstResultRow {
    pub query: String,
    pub first: Option<String>,
    pub source_type: Option<String>,
    pub kind: FirstResult,
    pub answer_rank: Option<usize>,
    pub hub: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedDocument {
    pub uri: String,
    pub source_type: String,
    pub chunks: usize,
}

pub fn classify_first(uri: &str, source_type: &str, answers: &[String]) -> FirstResult {
    if answers.iter().any(|a| a == uri) {
        return FirstResult::Answer;
    }
    if source_type == "transcript" {
        return FirstResult::Transcript;
    }
    answers
        .iter()
        .map(|answer| relation(uri, answer))
        .min()
        .unwrap_or(FirstResult::Elsewhere)
}

fn relation(uri: &str, answer: &str) -> FirstResult {
    let (Some((folder, name)), Some((answer_folder, answer_name))) =
        (uri.rsplit_once('/'), answer.rsplit_once('/'))
    else {
        return FirstResult::Elsewhere;
    };
    if folder == answer_folder {
        return if is_overview(folder, name) {
            FirstResult::Above
        } else if is_overview(answer_folder, answer_name) {
            FirstResult::Below
        } else {
            FirstResult::SameFolder
        };
    }
    if is_just_inside(answer_folder, folder) {
        FirstResult::Above
    } else if is_just_inside(folder, answer_folder) {
        FirstResult::Below
    } else {
        FirstResult::Elsewhere
    }
}

fn is_overview(folder: &str, name: &str) -> bool {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let stem = stem.to_lowercase();
    let folder_name = folder.rsplit('/').next().unwrap_or(folder).to_lowercase();
    stem == folder_name || OVERVIEW_NAMES.contains(&stem.as_str())
}

fn is_just_inside(inner: &str, outer: &str) -> bool {
    inner
        .strip_prefix(outer)
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(|rest| rest.split('/').count() <= FOLDERS_APART)
}

pub fn answer_rank(retrieved: &[String], answers: &[String]) -> Option<usize> {
    let mut seen: Vec<&String> = Vec::new();
    for uri in retrieved {
        if !seen.contains(&uri) {
            seen.push(uri);
        }
        if answers.contains(uri) {
            return Some(seen.len());
        }
    }
    None
}

pub fn chance_of(
    kind: FirstResult,
    source_type: Option<&str>,
    answers: &[String],
    documents: &[IndexedDocument],
) -> f64 {
    let (mut counted, mut wrong) = (0, 0);
    for document in documents {
        let found = classify_first(&document.uri, &document.source_type, answers);
        if found == FirstResult::Answer {
            continue;
        }
        wrong += document.chunks;
        if found == kind && source_type.is_none_or(|t| t == document.source_type) {
            counted += document.chunks;
        }
    }
    if wrong == 0 {
        0.0
    } else {
        counted as f64 / wrong as f64
    }
}

fn kinds_to_list(rows: &[FirstResultRow]) -> Vec<(FirstResult, Option<&str>)> {
    let mut kinds: Vec<(FirstResult, Option<&str>)> = rows
        .iter()
        .filter(|r| r.kind != FirstResult::Answer)
        .map(|r| match r.kind {
            FirstResult::Elsewhere => (r.kind, r.source_type.as_deref()),
            _ => (r.kind, None),
        })
        .collect();
    kinds.sort_unstable();
    kinds.dedup();
    kinds
}

pub fn render_first_results(
    rows: &[FirstResultRow],
    expected: &[Vec<String>],
    documents: &[IndexedDocument],
) -> String {
    let lost = |row: &FirstResultRow| row.answer_rank.is_none_or(|rank| rank > TOP);
    let right = rows
        .iter()
        .filter(|r| r.kind == FirstResult::Answer)
        .count();
    let mut table = format!(
        "  the answer came first for {right} of {} questions\n",
        rows.len()
    );
    if right == rows.len() {
        return table;
    }
    table.push_str(&format!(
        "\n  {:<26} {:>7} {:>10} {:>10}\n",
        "what came first instead", "first", "and lost", "by chance"
    ));
    for (kind, source_type) in kinds_to_list(rows) {
        let of_kind: Vec<&FirstResultRow> = rows
            .iter()
            .filter(|r| r.kind == kind)
            .filter(|r| source_type.is_none_or(|t| r.source_type.as_deref() == Some(t)))
            .collect();
        let label = match source_type {
            Some(source_type) => format!("{}, {source_type}", kind.label()),
            None => kind.label().to_string(),
        };
        let chance = if kind.can_come_from_the_index() {
            let expected_count: f64 = rows
                .iter()
                .zip(expected)
                .filter(|(r, _)| r.kind != FirstResult::Answer && r.kind.can_come_from_the_index())
                .map(|(_, answers)| chance_of(kind, source_type, answers, documents))
                .sum();
            format!("{expected_count:.1}")
        } else {
            "-".to_string()
        };
        table.push_str(&format!(
            "  {:<26} {:>7} {:>10} {:>10}\n",
            label,
            of_kind.len(),
            of_kind.iter().filter(|r| lost(r)).count(),
            chance
        ));
    }
    table.push_str(&format!(
        "  {:<26} {:>7} {:>10}\n",
        "total",
        rows.len() - right,
        rows.iter()
            .filter(|r| r.kind != FirstResult::Answer && lost(r))
            .count()
    ));
    table.push_str(
        "  `and lost` = the answer was not in the top five documents either, which is\n  \
         what recall@5 counts as a miss. `by chance` = how many first places each kind\n  \
         would take if a wrong chunk were drawn from the index at random.\n",
    );
    table
}
