use super::memory::MAX_TEXT_CHARS;
use crate::shared::domain::session_turn::SessionTurn;

const HEAD_CHARS: usize = 4000;

const TAIL_CHARS: usize = 8000;

const TOOL_BLOCKS: [(&str, &str); 13] = [
    ("<system-reminder>", "</system-reminder>"),
    ("<task-notification>", "</task-notification>"),
    ("<ide_opened_file>", "</ide_opened_file>"),
    ("<ide_selection>", "</ide_selection>"),
    ("<bash-input>", "</bash-input>"),
    ("<bash-stdout>", "</bash-stdout>"),
    ("<bash-stderr>", "</bash-stderr>"),
    ("<bash-exit-code>", "</bash-exit-code>"),
    ("<local-command-caveat>", "</local-command-caveat>"),
    ("<local-command-stdout>", "</local-command-stdout>"),
    ("<local-command-stderr>", "</local-command-stderr>"),
    ("[external_agent_tool_call", "[/external_agent_tool_call]"),
    (
        "[external_agent_tool_result",
        "[/external_agent_tool_result]",
    ),
];

pub fn distill_input(turns: &[SessionTurn]) -> String {
    let mut kept: Vec<String> = Vec::new();
    for turn in turns {
        let role = match turn.role.as_str() {
            "user" => "User",
            "assistant" => "Assistant",
            _ => continue,
        };
        let typed: Vec<String> = turn.typed_parts().map(without_tool_blocks).collect();
        let body = strip_spans(&typed.join("\n"), "<rhebok-context");
        let body = strip_spans(&body, "<br8n-context");
        let body = strip_spans(&body, "<command-");
        let lines: Vec<&str> = body
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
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

fn without_tool_blocks(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let block = TOOL_BLOCKS
            .iter()
            .find_map(|(open, close)| rest.strip_prefix(open)?.split_once(close));
        if let Some((_, after_block)) = block {
            rest = after_block;
            continue;
        }
        let line_end = rest.find('\n').map_or(rest.len(), |newline| newline + 1);
        kept.push_str(&rest[..line_end]);
        rest = &rest[line_end..];
    }
    kept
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
