use super::memory::MAX_TEXT_CHARS;

const HEAD_CHARS: usize = 4000;

const TAIL_CHARS: usize = 8000;

pub fn distill_input(session_markdown: &str) -> String {
    let mut kept: Vec<String> = Vec::new();
    for section in session_markdown.split("\n## ") {
        let Some((heading, body)) = section.split_once('\n') else {
            continue;
        };
        let heading = heading.trim_start_matches("## ");
        let role = if heading.starts_with("user") {
            "User"
        } else if heading.starts_with("assistant") {
            "Assistant"
        } else {
            continue;
        };
        let body = strip_spans(body, "<rhebok-context");
        let body = strip_spans(&body, "<br8n-context");
        let body = strip_spans(&body, "<command-");
        let lines: Vec<&str> = body
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("[tool:") && !l.starts_with("[result]"))
            .collect();
        if lines.is_empty() {
            continue;
        }
        kept.push(format!("{role}: {}", lines.join(" ")));
    }
    let joined = kept.join("\n");
    let n = joined.chars().count();
    if n <= HEAD_CHARS + TAIL_CHARS {
        return joined;
    }
    let head: String = joined.chars().take(HEAD_CHARS).collect();
    let tail: String = joined.chars().skip(n - TAIL_CHARS).collect();
    format!("{head}\n[…]\n{tail}")
}

fn strip_spans(text: &str, open_prefix: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(open_prefix) {
        out.push_str(&rest[..start]);
        let after_lt = &rest[start + 1..];
        let Some(gt) = after_lt.find('>') else {
            return out;
        };
        let name = &after_lt[..gt];
        if name.ends_with('/') {
            rest = &after_lt[gt + 1..];
            continue;
        }
        let close = format!("</{name}>");
        let after_open = &after_lt[gt + 1..];
        match after_open.find(close.as_str()) {
            Some(end) => rest = &after_open[end + close.len()..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

pub fn build_prompt(input: &str) -> String {
    format!(
        "Below is a coding session between a user and an AI assistant, with tool output removed.\n\n\
         <session>\n{input}\n</session>\n\n\
         Write 3 to 6 bullet points in the past tense describing what was worked on, what was \
         decided and why, what was tried and failed, and what was left unfinished. Name files, \
         commands and tools where they matter. Do not invent details that are not in the session. \
         If the session was trivial or contains no real work, answer with exactly: NOTHING\n\n\
         Bullets:"
    )
}

pub fn clip_summary(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.chars().count() <= MAX_TEXT_CHARS {
        return trimmed.to_string();
    }
    let mut out = String::new();
    for line in trimmed.lines() {
        if out.chars().count() + line.chars().count() + 1 > MAX_TEXT_CHARS {
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_string()
}
