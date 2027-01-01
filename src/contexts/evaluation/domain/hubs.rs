use crate::contexts::evaluation::domain::first_result::{
    FirstResult, FirstResultRow, IndexedDocument,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const NEIGHBOURS: usize = 10;
const CROWDS_FROM: usize = 3;
const CROWDING_SHOWN: usize = 5;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hubness {
    pub chunks: usize,
    pub asked: usize,
    pub skewness: f64,
    pub skewness_by_chance: f64,
    pub never_returned: f64,
    pub never_returned_by_chance: f64,
    pub most_returned: u32,
    pub hub_from: u32,
    pub hubs: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrowdingDocument {
    pub uri: String,
    pub questions: usize,
    pub chunks: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HubReport {
    pub hubness: Hubness,
    pub crowding: Vec<CrowdingDocument>,
}

pub fn hubness(times_returned: &[u32], asked: usize) -> Option<Hubness> {
    let chunks = times_returned.len();
    if chunks < 2 || asked == 0 {
        return None;
    }
    let n = chunks as f64;
    let mean = times_returned.iter().map(|&t| t as f64).sum::<f64>() / n;
    let moment = |power: i32| {
        times_returned
            .iter()
            .map(|&t| (t as f64 - mean).powi(power))
            .sum::<f64>()
            / n
    };
    let deviation = moment(2).sqrt();
    let hub_from = (mean + 2.0 * deviation).floor() as u32 + 1;
    let p = (NEIGHBOURS as f64 / (n - 1.0)).min(1.0);
    let chance_deviation = (asked as f64 * p * (1.0 - p)).sqrt();
    let count =
        |counted: &dyn Fn(u32) -> bool| times_returned.iter().filter(|&&t| counted(t)).count();
    Some(Hubness {
        chunks,
        asked,
        skewness: ratio(moment(3), deviation.powi(3)),
        skewness_by_chance: ratio(1.0 - 2.0 * p, chance_deviation),
        never_returned: count(&|t| t == 0) as f64 / n,
        never_returned_by_chance: (1.0 - p).powf(asked as f64),
        most_returned: times_returned.iter().copied().max().unwrap_or(0),
        hub_from,
        hubs: count(&|t| t >= hub_from),
    })
}

fn ratio(value: f64, by: f64) -> f64 {
    if by == 0.0 {
        0.0
    } else {
        value / by
    }
}

pub fn crowding_documents(
    retrieved: &[Vec<String>],
    answers: &[Vec<String>],
    k: usize,
    documents: &[IndexedDocument],
) -> Vec<CrowdingDocument> {
    let mut questions: BTreeMap<&String, usize> = BTreeMap::new();
    for (uris, answers) in retrieved.iter().zip(answers) {
        let mut top: Vec<&String> = Vec::with_capacity(k);
        for uri in uris {
            if top.len() == k {
                break;
            }
            if !top.contains(&uri) {
                top.push(uri);
            }
        }
        for uri in top.into_iter().filter(|uri| !answers.contains(uri)) {
            *questions.entry(uri).or_default() += 1;
        }
    }
    let mut crowding: Vec<CrowdingDocument> = questions
        .into_iter()
        .filter(|(_, questions)| *questions >= CROWDS_FROM)
        .map(|(uri, questions)| CrowdingDocument {
            uri: uri.clone(),
            questions,
            chunks: documents
                .iter()
                .filter(|d| d.uri == *uri)
                .map(|d| d.chunks)
                .sum(),
        })
        .collect();
    crowding.sort_by(|a, b| b.questions.cmp(&a.questions).then(a.uri.cmp(&b.uri)));
    crowding.truncate(CROWDING_SHOWN);
    crowding
}

pub fn render_hubs(
    hubness: &Hubness,
    first_results: &[FirstResultRow],
    crowding: &[CrowdingDocument],
    questions: usize,
) -> String {
    let h = hubness;
    let mut text = format!(
        "  asked {} of {} chunks for their {NEIGHBOURS} nearest neighbours\n\n  \
         {:<26} {:>10} {:>10}\n  \
         {:<26} {:>10.2} {:>10.2}\n  \
         {:<26} {:>9.1}% {:>9.1}%\n\n  \
         {} chunks are hubs, returned {} times or more; the largest was returned {}\n",
        h.asked,
        h.chunks,
        "",
        "measured",
        "by chance",
        "skewness",
        h.skewness,
        h.skewness_by_chance,
        "never returned",
        h.never_returned * 100.0,
        h.never_returned_by_chance * 100.0,
        h.hubs,
        h.hub_from,
        h.most_returned,
    );
    let (right, wrong): (Vec<&FirstResultRow>, Vec<&FirstResultRow>) = first_results
        .iter()
        .filter(|r| r.first.is_some())
        .partition(|r| r.kind == FirstResult::Answer);
    let from_hubs = |rows: &[&FirstResultRow]| rows.iter().filter(|r| r.hub).count();
    text.push_str(&format!(
        "  first results that are hubs: {} of {} wrong, {} of {} right\n",
        from_hubs(&wrong),
        wrong.len(),
        from_hubs(&right),
        right.len()
    ));
    if !crowding.is_empty() {
        text.push_str(&format!(
            "\n  in the top five without being the answer, out of {questions} questions, and the\n  \
             share of all chunks each document holds: a long document comes back more often\n"
        ));
        for document in crowding {
            text.push_str(&format!(
                "  {:>5} {:>6.1}%  {}\n",
                document.questions,
                document.chunks as f64 * 100.0 / h.chunks as f64,
                document.uri
            ));
        }
    }
    text
}
