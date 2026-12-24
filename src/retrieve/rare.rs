use crate::shared::infrastructure::pack::analyze::analyze;
use crate::shared::infrastructure::pack::Pack;

pub const RARE_PERCENT: u64 = 1;

fn is_rare(df: usize, rows: usize) -> bool {
    df == 1 || (df > 0 && (df as u64) * 100 <= (rows as u64) * RARE_PERCENT)
}

#[derive(Debug, Clone)]
struct EntityTerm {
    name: String,
    weight: f32,
    words: Vec<String>,
    rows: Vec<u32>,
}

impl EntityTerm {
    fn contained(&self, contains: &impl Fn(&str) -> bool, mentioning_row: Option<usize>) -> bool {
        let mentioned = mentioning_row
            .and_then(|row| u32::try_from(row).ok())
            .is_some_and(|row| self.rows.binary_search(&row).is_ok());
        mentioned || (!self.words.is_empty() && self.words.iter().all(|w| contains(w)))
    }
}

#[derive(Debug, Clone, Default)]
pub struct RareTerms {
    words: Vec<(String, f32)>,
    entities: Vec<EntityTerm>,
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
        let words: Vec<(String, f32)> = analyzed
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
        RareTerms {
            terms: words.clone(),
            words,
            entities: Vec::new(),
        }
    }

    pub fn from_query_with_entities(pack: &Pack, query: &str, entities: &[u32]) -> RareTerms {
        let mut rare = RareTerms::from_query(pack, query);
        let rows = pack.rows();
        let Some(names) = pack.entities() else {
            return rare;
        };
        for &entity in entities {
            let Some(name) = names.name(entity) else {
                continue;
            };
            if !pack
                .entity_row_count(entity)
                .is_ok_and(|count| is_rare(count, rows))
            {
                continue;
            }
            let Ok(mentions) = pack.rows_of_entity(entity) else {
                continue;
            };
            let mut words = analyze(name);
            words.sort();
            words.dedup();
            rare.entities.push(EntityTerm {
                name: name.to_string(),
                weight: (rows as f32 / mentions.len() as f32).ln(),
                words,
                rows: mentions,
            });
        }
        let kept: Vec<(String, f32)> = rare
            .words
            .iter()
            .filter(|(word, _)| !rare.replaced(word))
            .cloned()
            .collect();
        let named = rare.entities.iter().map(|e| (e.name.clone(), e.weight));
        rare.terms = kept.into_iter().chain(named).collect();
        rare
    }

    fn replaced(&self, word: &str) -> bool {
        self.entities
            .iter()
            .any(|e| e.words.iter().any(|w| w == word))
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    pub fn terms(&self) -> &[(String, f32)] {
        &self.terms
    }

    pub fn words_to_check(&self) -> Vec<&str> {
        let mut words: Vec<&str> = self
            .words
            .iter()
            .map(|(w, _)| w.as_str())
            .chain(
                self.entities
                    .iter()
                    .flat_map(|e| e.words.iter().map(String::as_str)),
            )
            .collect();
        words.sort_unstable();
        words.dedup();
        words
    }

    pub fn share(&self, contains: impl Fn(&str) -> bool) -> f32 {
        self.share_with(contains, None)
    }

    pub fn share_with(
        &self,
        contains: impl Fn(&str) -> bool,
        mentioning_row: Option<usize>,
    ) -> f32 {
        let by_words = fraction(self.words.iter().map(|(t, w)| (contains(t), *w)));
        if self.entities.is_empty() {
            return by_words;
        }
        let kept = self
            .words
            .iter()
            .filter(|(t, _)| !self.replaced(t))
            .map(|(t, w)| (contains(t), *w));
        let named = self
            .entities
            .iter()
            .map(|e| (e.contained(&contains, mentioning_row), e.weight));
        by_words.max(fraction(kept.chain(named)))
    }
}

fn fraction(terms: impl Iterator<Item = (bool, f32)>) -> f32 {
    let (matched, total) = terms.fold((0.0f32, 0.0f32), |(matched, total), (hit, w)| {
        (if hit { matched + w } else { matched }, total + w)
    });
    if total <= 0.0 {
        0.0
    } else {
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
pub(crate) mod fixtures {
    use crate::shared::infrastructure::pack::records::Record;
    use crate::shared::infrastructure::pack::Pack;

    pub const NAMED: usize = 300;
    pub const OTHER_WORDS: usize = 301;
    pub const MISSED: usize = 302;
    pub const PARTIAL: usize = 303;
    pub const ZANZIBAR: usize = 304;
    pub const COMMON_NAMED: [usize; 2] = [320, 321];
    pub const COMMON_MISSED: usize = 322;
    pub const GRAHAM_ONLY: usize = 330;
    pub const UNRARE_MENTIONS: std::ops::Range<usize> = 360..367;
    pub const ROWS: usize = 400;

    pub fn chunk(row: usize) -> String {
        format!("doc{row:04}:0")
    }

    fn text(row: usize) -> String {
        match row {
            NAMED => "Nelishia Pillay wrote on hyper-heuristics".into(),
            OTHER_WORDS => "N. Pillay reviewed the draft".into(),
            MISSED => "Nelishia Pillay chaired the panel".into(),
            PARTIAL => "Pillay alone wrote this".into(),
            ZANZIBAR => "a zanzibar archive trip".into(),
            320 | 321 => "Graham Kendall on scheduling".into(),
            COMMON_MISSED => "Graham Kendall on timetabling".into(),
            330..=339 => "graham filler words".into(),
            340..=349 => "kendall filler words".into(),
            360..=366 => "the records kept in Stone Town".into(),
            _ => "plain filler words".into(),
        }
    }

    fn mentions() -> Vec<(usize, &'static str)> {
        let mut m = vec![
            (NAMED, "Nelishia Pillay"),
            (OTHER_WORDS, "Nelishia Pillay"),
            (COMMON_NAMED[0], "Graham Kendall"),
            (COMMON_NAMED[1], "Graham Kendall"),
        ];
        m.extend(UNRARE_MENTIONS.map(|row| (row, "Zanzibar Archive")));
        m
    }

    pub fn named_pack() -> (tempfile::TempDir, std::sync::Arc<Pack>) {
        let dir = tempfile::tempdir().unwrap();
        let ids: Vec<String> = (0..ROWS).map(chunk).collect();
        let rows: Vec<(Record, Vec<f32>)> = (0..ROWS)
            .map(|row| {
                let mut v = vec![0.0; 8];
                v[row % 8] = 1.0;
                v[(row / 8) % 8] += 0.5;
                v[7 - row % 8] += 0.001 * row as f32;
                let record = Record {
                    chunk_id: chunk(row),
                    doc_id: format!("doc{row:04}"),
                    text: text(row),
                    heading_path: String::new(),
                    uri: format!("file:///{row}.md"),
                    title: format!("Title {row}"),
                    page_no: None,
                    source_type: "markdown".into(),
                    inbound: 0,
                    lifecycle: Default::default(),
                    last_used: None,
                    memory: None,
                    memory_text: None,
                    superseded_by: None,
                };
                (record, crate::embed::normalize(v))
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
        let documents: Vec<String> = (0..ROWS).map(|row| format!("doc{row:04}")).collect();
        let source = crate::shared::infrastructure::pack::graph::Source {
            chunks: (0..ROWS)
                .map(|row| (chunk(row), format!("doc{row:04}"), 0))
                .collect(),
            documents: documents.clone(),
            next_chunk: Vec::new(),
            links: Vec::new(),
            mentions: mentions()
                .into_iter()
                .map(|(row, name)| (chunk(row), name.to_string(), "person".to_string()))
                .collect(),
            eligible_documents: documents,
        };
        crate::shared::infrastructure::pack::graph::write(dir.path(), &ids, &source).unwrap();
        let pack = Pack::open(dir.path(), "test-model", 8).unwrap();
        (dir, std::sync::Arc::new(pack))
    }

    #[test]
    fn every_row_has_its_own_vector() {
        let (_d, pack) = named_pack();
        let mut seen: Vec<Vec<i32>> = (0..ROWS)
            .map(|row| {
                let v = pack.vector(row).unwrap().unwrap();
                v.iter().map(|x| (x * 1e4).round() as i32).collect()
            })
            .collect();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), ROWS);
    }

    pub fn entity(pack: &Pack, key: &str) -> u32 {
        pack.entities()
            .expect("the fixture publishes pack.entities")
            .lookup(key)
            .unwrap_or_else(|| panic!("{key} is linkable in the fixture"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::infrastructure::pack::records::Record;

    use super::fixtures::*;

    fn contains(pack: &Pack, row: usize) -> impl Fn(&str) -> bool + '_ {
        move |t: &str| pack.rows_with_term(t).binary_search(&row).is_ok()
    }

    fn main_share(pack: &Pack, rare: &RareTerms, row: usize) -> f32 {
        rare.share_with(contains(pack, row), Some(row))
    }

    fn words_only_share(pack: &Pack, rare: &RareTerms, row: usize) -> f32 {
        rare.share_with(contains(pack, row), None)
    }

    #[test]
    fn an_entity_term_replaces_its_words() {
        let (_d, pack) = named_pack();
        let words = RareTerms::from_query(&pack, "nelishia pillay");
        assert_eq!(words.terms().len(), 2, "nelishia and pillay are rare words");
        let e = entity(&pack, "nelishia pillay");
        let rare = RareTerms::from_query_with_entities(&pack, "nelishia pillay", &[e]);
        assert_eq!(
            rare.terms().len(),
            1,
            "one term, not three: {:?}",
            rare.terms()
        );
        assert_eq!(rare.terms()[0].0, "Nelishia Pillay");
        assert!((rare.terms()[0].1 - (ROWS as f32 / 2.0).ln()).abs() < 1e-6);
    }

    #[test]
    fn an_entity_term_keeps_the_words_it_is_not_made_of() {
        let (_d, pack) = named_pack();
        let e = entity(&pack, "nelishia pillay");
        let rare = RareTerms::from_query_with_entities(&pack, "nelishia pillay zanzibar", &[e]);
        let names: Vec<&str> = rare.terms().iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names.contains(&"Nelishia Pillay"));
        assert!(names.contains(&analyze("zanzibar")[0].as_str()));
    }

    #[test]
    fn a_chunk_with_the_words_but_no_mention_keeps_its_share() {
        let (_d, pack) = named_pack();
        let e = entity(&pack, "nelishia pillay");
        let rare = RareTerms::from_query_with_entities(&pack, "nelishia pillay", &[e]);
        assert!(
            !pack.rows_of_entity(e).unwrap().contains(&(MISSED as u32)),
            "fixture: the extractor missed this chunk"
        );
        assert_eq!(main_share(&pack, &rare, MISSED), 1.0);
    }

    #[test]
    fn a_chunk_that_mentions_the_entity_in_other_words_counts() {
        let (_d, pack) = named_pack();
        let e = entity(&pack, "nelishia pillay");
        let rare = RareTerms::from_query_with_entities(&pack, "nelishia pillay", &[e]);
        assert!(!contains(&pack, OTHER_WORDS)(&analyze("nelishia")[0]));
        assert_eq!(main_share(&pack, &rare, OTHER_WORDS), 1.0);
        assert!(
            words_only_share(&pack, &rare, OTHER_WORDS) < 0.5,
            "outside the main pack a row carries no mentions, so only its words count"
        );
    }

    #[test]
    fn a_chunk_the_extractor_missed_matches_an_entity_made_of_common_words() {
        let (_d, pack) = named_pack();
        assert!(
            RareTerms::from_query(&pack, "graham kendall").is_empty(),
            "fixture: neither word is rare on its own"
        );
        let e = entity(&pack, "graham kendall");
        let rare = RareTerms::from_query_with_entities(&pack, "graham kendall", &[e]);
        assert_eq!(rare.terms().len(), 1);
        for row in COMMON_NAMED {
            assert_eq!(main_share(&pack, &rare, row), 1.0);
        }
        assert_eq!(main_share(&pack, &rare, COMMON_MISSED), 1.0);
        assert_eq!(words_only_share(&pack, &rare, COMMON_MISSED), 1.0);
        assert_eq!(main_share(&pack, &rare, GRAHAM_ONLY), 0.0);
        assert_eq!(words_only_share(&pack, &rare, COMMON_NAMED[0]), 1.0);
    }

    #[test]
    fn an_entity_that_is_not_rare_leaves_its_words_alone() {
        let (_d, pack) = named_pack();
        let e = entity(&pack, "zanzibar archive");
        assert!(!is_rare(pack.rows_of_entity(e).unwrap().len(), pack.rows()));
        let words = RareTerms::from_query(&pack, "zanzibar archive");
        assert_eq!(words.terms().len(), 2);
        let rare = RareTerms::from_query_with_entities(&pack, "zanzibar archive", &[e]);
        assert_eq!(rare.terms(), words.terms());
        assert_eq!(main_share(&pack, &rare, ZANZIBAR), 1.0);
        assert_eq!(main_share(&pack, &rare, UNRARE_MENTIONS.start), 0.0);
    }

    #[test]
    fn a_query_naming_no_entity_keeps_its_rare_words() {
        let (_d, pack) = named_pack();
        let rare = RareTerms::from_query_with_entities(&pack, "nelishia pillay", &[]);
        assert_eq!(
            rare.terms(),
            RareTerms::from_query(&pack, "nelishia pillay").terms()
        );
    }

    #[test]
    fn no_chunk_falls_below_its_rare_word_share() {
        let (_d, pack) = named_pack();
        let nelishia = entity(&pack, "nelishia pillay");
        let graham = entity(&pack, "graham kendall");
        let zanzibar = entity(&pack, "zanzibar archive");
        let mut checked = 0;
        for (query, named) in [
            ("nelishia pillay", vec![nelishia]),
            ("nelishia pillay zanzibar", vec![nelishia]),
            ("graham kendall nelishia pillay", vec![graham, nelishia]),
            ("pillay graham kendall", vec![graham]),
            ("zanzibar archive pillay", vec![zanzibar]),
        ] {
            let before = RareTerms::from_query(&pack, query);
            let after = RareTerms::from_query_with_entities(&pack, query, &named);
            for row in 0..ROWS {
                let was = before.share(contains(&pack, row));
                for now in [
                    main_share(&pack, &after, row),
                    words_only_share(&pack, &after, row),
                ] {
                    assert!(
                        now + 1e-6 >= was,
                        "{query:?}: row {row} fell from {was} to {now}"
                    );
                }
                if was > 0.0 {
                    checked += 1;
                }
            }
        }
        assert!(
            checked >= 10,
            "the sweep must cover rows #123 lifts: {checked}"
        );
        let partial = RareTerms::from_query(&pack, "nelishia pillay");
        assert!(
            partial.share(contains(&pack, PARTIAL)) > 0.0,
            "fixture: a chunk with only part of the name has a #123 share to keep"
        );
    }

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
            memory_text: None,
            superseded_by: None,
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
