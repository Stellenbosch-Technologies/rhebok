use super::Mention;
use crate::shared::domain::entity_names::normalize;
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

const WINDOW_CAPITALS: usize = 4;

const NOISE_ACRONYMS: &[&str] = &[
    "ok", "us", "uk", "eu", "tv", "fyi", "todo", "faq", "nb", "ps", "am", "pm", "eta", "asap",
    "tbd", "tba", "tbc", "na", "id", "it", "aka", "btw", "imo", "lol", "omg", "eod", "wip", "diy",
    "rsvp", "tldr", "fixme", "ie", "eg", "cc", "re", "vs", "etc",
];

const COMMON_WORDS: &str = include_str!("common_words.txt");

const CONNECTORS: &[&str] = &[
    "of", "the", "de", "van", "der", "du", "la", "and", "for", "&",
];

const STOP_WORDS: &[&str] = &[
    "the", "a", "an", "this", "that", "these", "those", "in", "on", "at", "of", "for", "and", "or",
    "but", "with", "from", "to", "by", "as", "is", "are", "was", "were", "it", "we", "you", "they",
    "he", "she", "if", "when", "where", "what", "how", "why", "see", "also", "figure", "table",
    "chapter", "section", "however", "then", "there", "our", "my", "your", "his", "her", "its",
    "their", "some", "all", "each", "every", "both", "not", "no", "yes", "one", "two", "&",
];

static TOKEN: Lazy<Regex> = Lazy::new(|| Regex::new(r"[A-Za-z][A-Za-z'\u{2019}]*|&").unwrap());
static URL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\bhttps?://([A-Za-z0-9.\-]+)(?::\d+)?[A-Za-z0-9_\-./%?=&#~+:@]*").unwrap()
});
static ABSOLUTE_PATH: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:^|[\s(\x22'`])((?:~|\.{1,2})?(?:/[A-Za-z0-9_.\-]+){2,})").unwrap()
});
static RELATIVE_PATH: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\b[A-Za-z0-9_\-]+(?:/[A-Za-z0-9_.\-]+)*/[A-Za-z0-9_\-]+\.[A-Za-z]{1,5}\b").unwrap()
});
static ID: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b[A-Z]{2,6}-\d{1,5}\b").unwrap());
static ACRONYM: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b[A-Z][A-Z0-9]{1,6}s?\b").unwrap());
static HANDLE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?:^|[^A-Za-z0-9_@./])(@[A-Za-z][A-Za-z0-9_\-]{1,30})").unwrap());
static ROMAN: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^M{0,3}(CM|CD|D?C{0,3})(XC|XL|L?X{0,3})(IX|IV|V?I{0,3})$").unwrap());
static CAPITALISED: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[A-Z][a-z]+$").unwrap());

fn words() -> &'static HashSet<&'static str> {
    static WORDS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    WORDS.get_or_init(|| COMMON_WORDS.lines().collect())
}

fn is_common(lower: &str) -> bool {
    let set = words();
    if set.contains(lower) {
        return true;
    }
    let stems: Vec<String> = [
        ("ies", "y"),
        ("es", ""),
        ("s", ""),
        ("ing", ""),
        ("ing", "e"),
        ("ed", ""),
        ("ed", "e"),
        ("ied", "y"),
        ("er", ""),
        ("er", "e"),
        ("ers", ""),
        ("ly", ""),
    ]
    .iter()
    .filter_map(|(suffix, add)| {
        lower
            .strip_suffix(suffix)
            .filter(|stem| stem.len() >= 3)
            .map(|stem| format!("{stem}{add}"))
    })
    .collect();
    for stem in &stems {
        if set.contains(stem.as_str()) {
            return true;
        }
        let mut chars: Vec<char> = stem.chars().collect();
        if chars.len() >= 4 && chars[chars.len() - 1] == chars[chars.len() - 2] {
            chars.pop();
            if set.contains(chars.iter().collect::<String>().as_str()) {
                return true;
            }
        }
    }
    false
}

fn mask(text: &str, spans: impl Iterator<Item = (usize, usize)>) -> String {
    let mut covered = vec![false; text.len()];
    for (start, end) in spans {
        for flag in &mut covered[start..end] {
            *flag = true;
        }
    }
    text.char_indices()
        .map(|(index, character)| {
            if covered[index] {
                "#".repeat(character.len_utf8())
            } else {
                character.to_string()
            }
        })
        .collect()
}

fn strip_possessive(word: &str) -> &str {
    word.strip_suffix("'s")
        .or_else(|| word.strip_suffix("\u{2019}s"))
        .unwrap_or(word)
}

#[derive(Clone, Copy, PartialEq)]
enum Piece {
    Capital,
    Connector,
}

struct Run {
    words: Vec<(String, Piece)>,
}

fn is_stop(word: &str, piece: Piece) -> bool {
    piece == Piece::Connector || STOP_WORDS.contains(&word.to_lowercase().as_str())
}

fn windows(words: Vec<(String, Piece)>) -> Vec<Vec<(String, Piece)>> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < words.len() {
        if words[index].1 != Piece::Capital {
            index += 1;
            continue;
        }
        let mut window = vec![words[index].clone()];
        let mut capitals = 1;
        index += 1;
        while capitals < WINDOW_CAPITALS && index < words.len() {
            let mut look = index;
            while look < words.len() && words[look].1 == Piece::Connector {
                look += 1;
            }
            if look >= words.len() {
                break;
            }
            window.extend(words[index..=look].iter().cloned());
            capitals += 1;
            index = look + 1;
        }
        out.push(window);
    }
    out
}

fn name_from(run: Run) -> Vec<Mention> {
    windows(run.words).into_iter().filter_map(name_in).collect()
}

fn name_in(mut words: Vec<(String, Piece)>) -> Option<Mention> {
    while words.first().is_some_and(|(w, p)| is_stop(w, *p)) {
        words.remove(0);
    }
    while words.last().is_some_and(|(w, p)| is_stop(w, *p)) {
        words.pop();
    }
    let capitals = words.iter().filter(|(_, p)| *p == Piece::Capital).count();
    if capitals < 2 {
        return None;
    }
    let first = words[0].0.to_lowercase();
    if first.len() >= 5 && first.ends_with("ing") && is_common(&first) {
        return None;
    }
    let all_common = words
        .iter()
        .filter(|(_, p)| *p == Piece::Capital)
        .all(|(w, _)| is_common(&w.to_lowercase()));
    if all_common {
        return None;
    }
    let name = words
        .iter()
        .map(|(w, _)| w.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    Some(Mention {
        key: normalize(&name),
        name,
        kind: "name",
    })
}

fn names(text: &str) -> Vec<Mention> {
    let mut found = Vec::new();
    let mut run = Run { words: Vec::new() };
    let mut previous_end: Option<usize> = None;
    for token in TOKEN.find_iter(text) {
        let contiguous = previous_end
            .map(|end| {
                let gap = &text[end..token.start()];
                !gap.is_empty() && gap.chars().all(|c| c == ' ' || c == '\t')
            })
            .unwrap_or(false);
        if !contiguous && !run.words.is_empty() {
            let finished = std::mem::replace(&mut run, Run { words: Vec::new() });
            found.extend(name_from(finished));
        }
        previous_end = Some(token.end());
        let word = strip_possessive(token.as_str());
        if CAPITALISED.is_match(word) {
            run.words.push((word.to_string(), Piece::Capital));
        } else if CONNECTORS.contains(&word) {
            run.words.push((word.to_string(), Piece::Connector));
        } else if !run.words.is_empty() {
            let finished = std::mem::replace(&mut run, Run { words: Vec::new() });
            found.extend(name_from(finished));
        }
    }
    if !run.words.is_empty() {
        found.extend(name_from(run));
    }
    found
}

fn mention(name: &str, kind: &'static str) -> Mention {
    Mention {
        key: normalize(name),
        name: name.to_string(),
        kind,
    }
}

pub fn extract_patterns(text: &str) -> Vec<Mention> {
    let mut found = Vec::new();

    for caps in URL.captures_iter(text) {
        let host = caps[1].trim_matches('.').to_lowercase();
        let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
        if host.contains('.') {
            found.push(mention(&host, "domain"));
        }
    }
    let without_urls = mask(text, URL.find_iter(text).map(|m| (m.start(), m.end())));

    let paths: Vec<(usize, usize)> = ABSOLUTE_PATH
        .captures_iter(&without_urls)
        .filter_map(|c| c.get(1))
        .chain(RELATIVE_PATH.find_iter(&without_urls))
        .map(|m| (m.start(), m.end()))
        .collect();
    for (start, end) in &paths {
        found.push(mention(&without_urls[*start..*end], "path"));
    }
    let plain = mask(&without_urls, paths.into_iter());

    for m in ID.find_iter(&plain) {
        found.push(mention(m.as_str(), "id"));
    }
    let without_ids = mask(&plain, ID.find_iter(&plain).map(|m| (m.start(), m.end())));

    for caps in HANDLE.captures_iter(&without_ids) {
        found.push(mention(&caps[1], "handle"));
    }

    for m in ACRONYM.find_iter(&without_ids) {
        let raw = m.as_str();
        let name = raw
            .strip_suffix('s')
            .filter(|rest| rest.len() >= 2)
            .unwrap_or(raw);
        let lower = name.to_lowercase();
        let has_digit = name.chars().any(|c| c.is_ascii_digit());
        if has_digit
            || ROMAN.is_match(name)
            || NOISE_ACRONYMS.contains(&lower.as_str())
            || is_common(&lower)
        {
            continue;
        }
        found.push(mention(name, "acronym"));
    }

    found.extend(names(&without_ids));

    found.sort();
    found.dedup_by(|later, earlier| later.key == earlier.key);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::domain::entity_names::normalize;

    fn pairs(text: &str) -> Vec<(String, &'static str)> {
        extract_patterns(text)
            .into_iter()
            .map(|m| (m.key, m.kind))
            .collect()
    }

    fn pair(key: &str, kind: &'static str) -> (String, &'static str) {
        (key.to_string(), kind)
    }

    #[test]
    fn finds_people_ids_and_domains() {
        let got = pairs("Nelishia Pillay cited ADR-0004 on https://github.com/x");
        assert_eq!(
            got,
            vec![
                pair("adr-0004", "id"),
                pair("github.com", "domain"),
                pair("nelishia pillay", "name"),
            ]
        );
    }

    #[test]
    fn drops_headings_of_common_words() {
        assert!(pairs("Index Creation Guidelines").is_empty());
        assert!(pairs("Multiple Optimal Solutions").is_empty());
    }

    #[test]
    fn drops_code_identifiers_and_digit_acronyms() {
        assert!(pairs("wcReverseWords G23 B02 assertNotNull").is_empty());
    }

    #[test]
    fn strips_a_leading_stop_word() {
        assert_eq!(
            pairs("The Kellogg School of Management"),
            vec![pair("kellogg school of management", "name")]
        );
    }

    #[test]
    fn strips_a_trailing_stop_word() {
        assert_eq!(
            pairs("Nelishia Pillay and"),
            vec![pair("nelishia pillay", "name")]
        );
    }

    #[test]
    fn a_long_run_still_yields_the_name_inside_it() {
        let got = extract_patterns("Dr Nelishia Pillay Head Computing");
        assert!(got.iter().any(|m| m.key.contains("nelishia pillay")));
    }

    #[test]
    fn a_six_word_run_is_matched_in_greedy_windows_of_four_then_two() {
        assert_eq!(
            pairs("Alphaxq Betaxq Gammaxq Deltaxq Epsilonxq Zetaxq"),
            vec![
                pair("alphaxq betaxq gammaxq deltaxq", "name"),
                pair("epsilonxq zetaxq", "name"),
            ]
        );
    }

    #[test]
    fn a_window_leaves_no_single_word_behind() {
        assert_eq!(
            pairs("Alphaxq Betaxq Gammaxq Deltaxq Epsilonxq"),
            vec![pair("alphaxq betaxq gammaxq deltaxq", "name")]
        );
    }

    #[test]
    fn chat_and_document_noise_is_not_an_acronym() {
        let text = "OK US UK EU TV FYI TODO FAQ NB PS AM PM ETA ASAP TBD NA ID IT";
        assert!(pairs(text).is_empty());
        assert_eq!(pairs("OK, see NASA"), vec![pair("nasa", "acronym")]);
    }

    #[test]
    fn a_name_made_only_of_common_words_is_dropped_by_design() {
        assert!(pairs("Sterling Bank").is_empty());
        assert_eq!(
            pairs("Kellogg Sterling"),
            vec![pair("kellogg sterling", "name")]
        );
    }

    #[test]
    fn masking_never_splits_a_multibyte_character() {
        let got = pairs("caf\u{e9} https://example.com/x \u{2603} Nelishia Pillay");
        assert!(got.contains(&pair("nelishia pillay", "name")));
    }

    #[test]
    fn normalize_strips_possessives_and_case() {
        assert_eq!(normalize("Pillay\u{2019}s"), "pillay");
        assert_eq!(normalize("  Nelishia   Pillay's "), "nelishia pillay");
    }

    #[test]
    fn a_run_led_by_a_gerund_is_dropped() {
        assert!(pairs("Creating Nelishia Pillay").is_empty());
    }

    #[test]
    fn a_sentence_boundary_ends_a_run() {
        assert!(pairs("New. York").is_empty());
        assert!(pairs("Nelishia\nPillay").is_empty());
    }

    #[test]
    fn acronyms_keep_uncommon_letters_and_drop_roman_numerals() {
        assert_eq!(
            pairs("The ADR and the APIs, see section III"),
            vec![pair("adr", "acronym"), pair("api", "acronym")]
        );
    }

    #[test]
    fn finds_paths_handles_and_hosts_without_double_counting() {
        let got = pairs(
            "edit src/entities/mod.rs or /etc/hosts, ping @nelishia, mail a@b.org, see https://www.Example.com:8080/Some/Path",
        );
        assert_eq!(
            got,
            vec![
                pair("/etc/hosts", "path"),
                pair("@nelishia", "handle"),
                pair("example.com", "domain"),
                pair("src/entities/mod.rs", "path"),
            ]
        );
    }

    #[test]
    fn mentions_are_sorted_and_deduplicated_by_key() {
        let got = pairs("Nelishia Pillay met nelishia pillay's friend Nelishia Pillay");
        assert_eq!(got, vec![pair("nelishia pillay", "name")]);
        let keys: Vec<String> = extract_patterns("XQZ QQ and ABC")
            .into_iter()
            .map(|m| m.key)
            .collect();
        assert_eq!(keys, vec!["abc", "qq", "xqz"]);
    }

    #[test]
    fn the_embedded_word_list_is_loaded_once_and_lowercase() {
        assert!(words().len() > 20_000);
        assert!(words()
            .iter()
            .all(|w| w.chars().all(|c| c.is_ascii_lowercase())));
    }
}
