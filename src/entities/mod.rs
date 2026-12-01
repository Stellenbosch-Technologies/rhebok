mod extractor;
mod patterns;

pub use extractor::Extractor;

pub use patterns::extract_patterns;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Mention {
    pub key: String,
    pub name: String,
    pub kind: &'static str,
}

pub const EXTRACTOR_KINDS: [&str; 11] = [
    "person",
    "organisation",
    "place",
    "product",
    "event",
    "name",
    "id",
    "acronym",
    "path",
    "domain",
    "handle",
];

pub fn normalize(name: &str) -> String {
    let collapsed = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let lowered = collapsed.to_lowercase();
    for suffix in ["'s", "\u{2019}s"] {
        if let Some(stripped) = lowered.strip_suffix(suffix) {
            return stripped.to_string();
        }
    }
    lowered
}

pub const MAX_NAME_WORDS: usize = 8;

pub trait NameIndex {
    fn lookup(&self, key: &str) -> Option<u32>;
    fn has_key_starting_with(&self, prefix: &str) -> bool;
}

impl NameIndex for crate::pack::entities::Reader {
    fn lookup(&self, key: &str) -> Option<u32> {
        crate::pack::entities::Reader::lookup(self, key)
    }

    fn has_key_starting_with(&self, prefix: &str) -> bool {
        crate::pack::entities::Reader::has_key_starting_with(self, prefix)
    }
}

pub const MAX_QUERY_ENTITIES: usize = 4;

pub fn match_entities(pack: &crate::pack::Pack, query: &str) -> Vec<u32> {
    match pack.entities() {
        Some(names) => rarest_of(match_names(query, names), |entity| {
            pack.entity_row_count(entity).ok()
        }),
        None => Vec::new(),
    }
}

fn rarest_of(matched: Vec<u32>, row_count: impl Fn(u32) -> Option<usize>) -> Vec<u32> {
    if matched.len() <= MAX_QUERY_ENTITIES {
        return matched;
    }
    let mut ranked: Vec<(usize, u32)> = matched
        .iter()
        .filter_map(|&e| Some((row_count(e)?, e)))
        .collect();
    ranked.sort_unstable();
    ranked.truncate(MAX_QUERY_ENTITIES);
    let kept: Vec<u32> = ranked.into_iter().map(|(_, e)| e).collect();
    matched.into_iter().filter(|e| kept.contains(e)).collect()
}

const OPENING: &[char] = &['"', '\'', '(', '[', '{', '<', '\u{201c}', '\u{2018}'];
const CLOSING: &[char] = &[
    '"', '\'', ')', ']', '}', '>', '.', ',', ';', ':', '!', '?', '\u{201d}', '\u{2019}',
];

pub fn match_names(query: &str, names: &impl NameIndex) -> Vec<u32> {
    let lowered = query.to_lowercase();
    let mut text = String::with_capacity(lowered.len());
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for word in lowered.split_whitespace() {
        if !text.is_empty() {
            text.push(' ');
        }
        let from = text.len();
        text.push_str(word);
        spans.push((from, text.len()));
    }
    let mut found: Vec<(usize, usize, u32)> = Vec::new();
    for (start, &(from, _)) in spans.iter().enumerate() {
        let longest = MAX_NAME_WORDS.min(spans.len() - start);
        for len in 1..=longest {
            let to = spans[start + len - 1].1;
            if let Some(entity) = phrase_entity(&text[from..to], names) {
                found.push((len, start, entity));
            }
            if len == longest || !a_longer_name_can_start(&text[from..=to], names) {
                break;
            }
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut taken = vec![false; spans.len()];
    let mut chosen: Vec<(usize, u32)> = Vec::new();
    for (len, start, entity) in found {
        let span = &mut taken[start..start + len];
        if span.iter().any(|t| *t) {
            continue;
        }
        span.fill(true);
        chosen.push((start, entity));
    }
    chosen.sort_unstable();
    let mut matched = Vec::with_capacity(chosen.len());
    for (_, entity) in chosen {
        if !matched.contains(&entity) {
            matched.push(entity);
        }
    }
    matched
}

fn a_longer_name_can_start(phrase_and_space: &str, names: &impl NameIndex) -> bool {
    let opened = phrase_and_space.trim_start_matches(OPENING);
    names.has_key_starting_with(phrase_and_space)
        || (opened != phrase_and_space && names.has_key_starting_with(opened))
}

fn phrase_entity(raw: &str, names: &impl NameIndex) -> Option<u32> {
    let trimmed = raw.trim_start_matches(OPENING).trim_end_matches(CLOSING);
    let bare = trimmed
        .strip_suffix("'s")
        .or_else(|| trimmed.strip_suffix("\u{2019}s"))
        .unwrap_or(trimmed);
    names
        .lookup(raw)
        .or_else(|| (trimmed != raw && !trimmed.is_empty()).then(|| names.lookup(trimmed))?)
        .or_else(|| (bare != trimmed && !bare.is_empty()).then(|| names.lookup(bare))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Keys<'a>(&'a [&'a str]);

    impl NameIndex for Keys<'_> {
        fn lookup(&self, key: &str) -> Option<u32> {
            self.0.iter().position(|k| *k == key).map(|at| at as u32)
        }

        fn has_key_starting_with(&self, prefix: &str) -> bool {
            self.0.iter().any(|k| k.starts_with(prefix))
        }
    }

    fn matched(keys: &[&str], query: &str) -> Vec<String> {
        match_names(query, &Keys(keys))
            .into_iter()
            .map(|e| keys[e as usize].to_string())
            .collect()
    }

    #[test]
    fn six_matched_entities_are_cut_to_the_four_with_the_fewest_rows() {
        let counts = [30usize, 5, 80, 5, 2, 9];
        let matched: Vec<u32> = (0..6).collect();
        assert_eq!(
            rarest_of(matched, |e| Some(counts[e as usize])),
            vec![1, 3, 4, 5]
        );
    }

    #[test]
    fn a_tie_on_row_count_keeps_the_lower_entity_ordinal() {
        let matched: Vec<u32> = vec![9, 7, 8, 6, 5, 4];
        assert_eq!(rarest_of(matched, |_| Some(3)), vec![7, 6, 5, 4]);
    }

    #[test]
    fn an_entity_whose_row_count_cannot_be_read_is_dropped_not_ranked_rarest() {
        let matched: Vec<u32> = (0..6).collect();
        let counts = [Some(9usize), None, Some(8), Some(7), Some(6), Some(5)];
        assert_eq!(rarest_of(matched, |e| counts[e as usize]), vec![2, 3, 4, 5]);
    }

    #[test]
    fn four_or_fewer_matches_are_untouched_and_never_counted() {
        let matched: Vec<u32> = vec![3, 1, 2, 0];
        assert_eq!(rarest_of(matched.clone(), |_| unreachable!()), matched);
    }

    #[test]
    fn a_name_inside_a_longer_word_is_not_matched() {
        let keys = ["pillay", "nelishia pillay", "ada"];
        assert!(matched(&keys, "the pillayism of it").is_empty());
        assert!(matched(&keys, "we flew to canada").is_empty());
        assert!(matched(&keys, "nelishia pillays group").is_empty());
        assert_eq!(matched(&keys, "xnelishia pillay"), ["pillay"]);
        assert_eq!(matched(&keys, "ask ada"), ["ada"]);
    }

    #[test]
    fn a_name_across_a_sentence_boundary_is_not_matched() {
        let keys = ["nelishia pillay"];
        assert!(matched(&keys, "I met Nelishia. Pillay said no").is_empty());
        assert!(matched(&keys, "I met Nelishia? Pillay said no").is_empty());
        assert!(matched(&keys, "Nelishia, Pillay and others").is_empty());
        assert_eq!(
            matched(&keys, "who is Nelishia Pillay?"),
            ["nelishia pillay"]
        );
    }

    #[test]
    fn a_name_keeps_its_own_inner_punctuation() {
        let keys = ["n. pillay", "adr-0004", "example.com"];
        assert_eq!(matched(&keys, "what did N. Pillay say"), ["n. pillay"]);
        assert_eq!(matched(&keys, "which ADR replaced ADR-0004?"), ["adr-0004"]);
        assert_eq!(matched(&keys, "is example.com up."), ["example.com"]);
    }

    #[test]
    fn a_possessive_or_bracket_around_a_name_still_matches() {
        let keys = ["nelishia pillay"];
        for query in [
            "what did Nelishia Pillay's group publish",
            "what did Nelishia Pillay\u{2019}s group publish",
            "the paper (Nelishia Pillay) wrote",
            "\"Nelishia   Pillay\" said",
        ] {
            assert_eq!(matched(&keys, query), ["nelishia pillay"], "{query}");
        }
    }

    #[test]
    fn the_longest_name_wins_and_names_do_not_overlap() {
        let keys = [
            "graham kendall",
            "kendall square research",
            "pillay",
            "nelishia pillay",
        ];
        assert_eq!(
            matched(&keys, "graham kendall square research"),
            ["kendall square research"]
        );
        assert_eq!(matched(&keys, "nelishia pillay"), ["nelishia pillay"]);
        assert_eq!(
            matched(&keys, "pillay met graham kendall and nelishia pillay"),
            ["pillay", "graham kendall", "nelishia pillay"]
        );
    }

    #[test]
    fn a_name_named_twice_is_matched_once() {
        let keys = ["pillay"];
        assert_eq!(matched(&keys, "pillay and pillay"), ["pillay"]);
    }

    #[test]
    fn a_name_longer_than_the_cap_is_not_looked_up() {
        let long = "a b c d e f g h i";
        assert_eq!(long.split(' ').count(), MAX_NAME_WORDS + 1);
        assert!(matched(&[long], long).is_empty());
        let fits = "a b c d e f g h";
        assert_eq!(matched(&[fits], fits), [fits]);
    }
}
