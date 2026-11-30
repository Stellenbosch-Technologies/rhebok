use crate::pack::analyze::analyze;
use crate::pack::Pack;

pub const RARE_PERCENT: u64 = 1;

fn is_rare(df: usize, rows: usize) -> bool {
    df == 1 || (df > 0 && (df as u64) * 100 <= (rows as u64) * RARE_PERCENT)
}

#[derive(Debug, Clone, Default)]
pub struct RareTerms {
    terms: Vec<(String, f32)>,
}

impl RareTerms {
    pub fn none() -> RareTerms {
        RareTerms::default()
    }

    pub fn from_query(pack: &Pack, query: &str) -> RareTerms {
        let rows = pack.rows();
        if rows == 0 {
            return RareTerms::none();
        }
        let mut analyzed = analyze(query);
        analyzed.sort();
        analyzed.dedup();
        let terms = analyzed
            .into_iter()
            .filter_map(|term| {
                let df = pack.term_df(&term);
                if is_rare(df, rows) {
                    let weight = (rows as f32 / df as f32).ln();
                    Some((term, weight))
                } else {
                    None
                }
            })
            .collect();
        RareTerms { terms }
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    pub fn terms(&self) -> &[(String, f32)] {
        &self.terms
    }

    pub fn share(&self, contains: impl Fn(&str) -> bool) -> f32 {
        let total: f32 = self.terms.iter().map(|(_, w)| w).sum();
        if total <= 0.0 {
            return 0.0;
        }
        let matched: f32 = self
            .terms
            .iter()
            .filter(|(t, _)| contains(t))
            .map(|(_, w)| w)
            .sum();
        matched / total
    }
}

pub fn boosted(relevance: f32, strength: f32, share: f32) -> f32 {
    if relevance > 0.0 {
        (relevance + (1.0 - relevance) * strength * share).clamp(0.0, 1.0)
    } else {
        relevance
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::records::Record;

    fn record(i: usize, text: String) -> Record {
        Record {
            chunk_id: format!("doc{i:04}:0"),
            doc_id: format!("doc{i:04}"),
            text,
            heading_path: String::new(),
            uri: format!("file:///{i}.md"),
            title: format!("Title {i}"),
            page_no: None,
            source_type: "markdown".into(),
            inbound: 0,
            lifecycle: Default::default(),
            last_used: None,
            memory: None,
        }
    }

    fn pack_of(texts: Vec<String>) -> (tempfile::TempDir, Pack) {
        let dir = tempfile::tempdir().unwrap();
        let rows: Vec<(Record, Vec<f32>)> = texts
            .into_iter()
            .enumerate()
            .map(|(i, t)| {
                let mut v = vec![0.0; 8];
                v[i % 8] = 1.0;
                (record(i, t), v)
            })
            .collect();
        Pack::build(
            dir.path(),
            "test-model",
            8,
            rows,
            &Default::default(),
            &Default::default(),
        )
        .unwrap();
        let pack = Pack::open(dir.path(), "test-model", 8).unwrap();
        (dir, pack)
    }

    fn filler_pack(extra: &[(usize, &str)]) -> (tempfile::TempDir, Pack) {
        let texts = (0..400)
            .map(|i| {
                let mut t = String::from("plain filler words");
                if i < 200 {
                    t.push_str(" sudoku");
                }
                for (row, word) in extra {
                    if *row == i {
                        t.push(' ');
                        t.push_str(word);
                    }
                }
                t
            })
            .collect();
        pack_of(texts)
    }

    #[test]
    fn rarity_is_one_percent_of_rows_counted_exactly() {
        assert!(!is_rare(0, 400));
        assert!(is_rare(1, 99));
        assert!(!is_rare(2, 99));
        assert!(is_rare(1, 100));
        assert!(is_rare(1, 199));
        assert!(!is_rare(2, 199));
        assert!(is_rare(2, 200));
        assert!(is_rare(4, 400));
        assert!(!is_rare(5, 400));
    }

    #[test]
    fn a_word_in_one_chunk_is_rare_in_a_pack_of_any_size() {
        for rows in 2..100 {
            assert!(is_rare(1, rows), "df 1 of {rows} rows");
            assert!(!is_rare(2, rows), "df 2 of {rows} rows");
        }
    }

    #[test]
    fn the_floor_changes_nothing_from_one_hundred_rows_up() {
        for rows in 100..=5_000usize {
            for df in 0..=rows / 50 {
                let percent_only = df > 0 && (df as u64) * 100 <= (rows as u64) * RARE_PERCENT;
                assert_eq!(is_rare(df, rows), percent_only, "df {df} of {rows} rows");
            }
        }
    }

    #[test]
    fn boosted_lifts_toward_one_by_strength_times_share() {
        assert!((boosted(0.80, 0.5, 1.0) - 0.90).abs() < 1e-6);
        assert!((boosted(0.835, 0.5, 0.0) - 0.835).abs() < 1e-6);
        assert!(boosted(0.99, 1.0, 1.0) <= 1.0);
    }

    #[test]
    fn a_full_lift_of_a_high_relevance_never_passes_one() {
        assert!(boosted(0.8, 1.5, 1.0) <= 1.0);
    }

    #[test]
    fn an_unmeasured_relevance_is_never_lifted() {
        assert_eq!(boosted(0.0, 1.0, 1.0), 0.0);
    }

    #[test]
    fn a_query_without_rare_terms_has_no_share() {
        let (_d, pack) = filler_pack(&[]);
        let rare = RareTerms::from_query(&pack, "sudoku the of");
        assert!(rare.is_empty());
        assert_eq!(rare.share(|_| true), 0.0);
    }

    #[test]
    fn a_term_absent_from_the_pack_does_not_dilute_the_share() {
        let (_d, pack) = filler_pack(&[(300, "pillay")]);
        let rare = RareTerms::from_query(&pack, "pillay qqqnotindexed");
        assert_eq!(rare.terms().len(), 1);
        let pillay = analyze("pillay")[0].clone();
        assert_eq!(rare.share(|t| t == pillay), 1.0);
    }

    #[test]
    fn a_chunk_matching_one_of_many_rare_terms_gets_a_small_share() {
        let words: Vec<String> = (0..10)
            .map(|i| format!("{}zq", (b'a' + i as u8) as char).repeat(2))
            .collect();
        let extra: Vec<(usize, &str)> = words
            .iter()
            .enumerate()
            .map(|(i, w)| (300 + i, w.as_str()))
            .collect();
        let (_d, pack) = filler_pack(&extra);
        let rare = RareTerms::from_query(&pack, &words.join(" "));
        assert_eq!(rare.terms().len(), 10);
        let first = rare.terms()[0].0.clone();
        assert!((rare.share(|t| t == first) - 0.1).abs() < 1e-6);
    }

    #[test]
    fn a_repeated_query_term_counts_once() {
        let (_d, pack) = filler_pack(&[(300, "pillay"), (301, "zanzibar")]);
        let rare = RareTerms::from_query(&pack, "pillay pillay zanzibar");
        assert_eq!(rare.terms().len(), 2);
        let pillay = analyze("pillay")[0].clone();
        assert!((rare.share(|t| t == pillay) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_rarer_term_carries_more_of_the_share() {
        let (_d, pack) = filler_pack(&[(300, "pillay"), (301, "zanzibar"), (302, "zanzibar")]);
        let rare = RareTerms::from_query(&pack, "pillay zanzibar");
        assert_eq!(rare.terms().len(), 2);
        let pillay = analyze("pillay")[0].clone();
        let zanzibar = analyze("zanzibar")[0].clone();
        let rarer = rare.share(|t| t == pillay);
        let commoner = rare.share(|t| t == zanzibar);
        let expected = 400f32.ln() / (400f32.ln() + 200f32.ln());
        assert!((rarer - expected).abs() < 1e-6);
        assert!(rarer > commoner);
    }

    #[test]
    fn the_query_is_analyzed_like_the_postings() {
        let (_d, pack) = filler_pack(&[(300, "pillay")]);
        let rare = RareTerms::from_query(&pack, "Pillay's paper");
        assert_eq!(rare.terms()[0].0, analyze("Pillay")[0]);
    }

    #[test]
    fn a_term_in_one_percent_of_rows_is_rare_and_one_row_more_is_not() {
        let (_d, pack) = filler_pack(&[
            (300, "quartz"),
            (301, "quartz"),
            (302, "quartz"),
            (303, "quartz"),
            (310, "basalt"),
            (311, "basalt"),
            (312, "basalt"),
            (313, "basalt"),
            (314, "basalt"),
        ]);
        let quartz = analyze("quartz")[0].clone();
        let basalt = analyze("basalt")[0].clone();
        let rare = RareTerms::from_query(&pack, "quartz basalt");
        assert_eq!(rare.terms().len(), 1);
        assert_eq!(rare.terms()[0].0, quartz);
        assert_ne!(rare.terms()[0].0, basalt);
    }
}
