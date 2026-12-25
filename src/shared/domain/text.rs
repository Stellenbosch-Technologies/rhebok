const RESERVED_TAG_PREFIXES: &[&str] = &["rhebok-", "br8n-", "system-reminder"];

const OPENING_ANGLES: &[char] = &['<', '\u{fe64}', '\u{ff1c}'];

const SLASHES: &[char] = &['/', '\u{ff0f}'];

const ESCAPED_ANGLE: &str = "&lt;";

const QUOTE_MARK: &str = ">";

pub fn escape_reserved_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        if OPENING_ANGLES.contains(&c) && names_a_reserved_tag(&text[at + c.len_utf8()..]) {
            out.push_str(ESCAPED_ANGLE);
        } else {
            out.push(c);
        }
    }
    out
}

fn is_ignorable(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{34f}'
            | '\u{61c}'
            | '\u{115f}'..='\u{1160}'
            | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{fff0}'..='\u{fffb}'
            | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e0fff}'
    )
}

fn is_visible(c: &char) -> bool {
    !is_ignorable(*c)
}

fn names_a_reserved_tag(after_angle: &str) -> bool {
    let mut name = after_angle.chars().filter(is_visible).peekable();
    while name.next_if(|c| c.is_whitespace()).is_some() {}
    if name.next_if(|c| SLASHES.contains(c)).is_some() {
        while name.next_if(|c| c.is_whitespace()).is_some() {}
    }
    RESERVED_TAG_PREFIXES.iter().any(|prefix| {
        let mut rest = name.clone();
        prefix
            .chars()
            .all(|p| rest.next().is_some_and(|c| c.eq_ignore_ascii_case(&p)))
    })
}

fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{0b}' | '\u{0c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

fn lines_of(text: &str) -> impl Iterator<Item = &str> {
    text.split("\r\n")
        .flat_map(|part| part.split(is_line_break))
}

pub fn one_line(text: &str) -> String {
    lines_of(text)
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn quote_lines(text: &str) -> String {
    lines_of(text.trim())
        .map(|l| {
            let l = l.trim_end();
            if l.is_empty() {
                QUOTE_MARK.to_string()
            } else {
                format!("{QUOTE_MARK} {l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn install_command(exe: &std::path::Path) -> String {
    format!("\"{}\" install", exe.display())
}
