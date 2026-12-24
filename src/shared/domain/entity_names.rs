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
