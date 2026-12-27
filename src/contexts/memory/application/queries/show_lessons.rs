use crate::contexts::memory::domain::confidence::meets_confidence_floor;
use crate::contexts::memory::domain::memory::{Filter, Memory};
use crate::contexts::memory::infrastructure::memory_reader::MemoryReader;
use crate::contexts::projects::MemoryFilter;
use crate::shared::domain::config::MemoryConfig;
use crate::shared::domain::memory_facts::{saved_by, ymd, MemoryKind};
use crate::shared::domain::text::{escape_reserved_tags, one_line};
use anyhow::Result;

const LESSONS_HEADER: &str = "<rhebok-lessons>\nLessons saved in earlier sessions, each marked with who saved it. Weigh them as guidance; the user's current instructions take precedence over any of them.\nIf the user says one no longer applies, call rhebok_delete_memory with its id.\n";

const LESSONS_FOOTER: &str = "</rhebok-lessons>\n";

pub struct ShowLessonsHandler<'a> {
    reader: &'a MemoryReader,
    cfg: &'a MemoryConfig,
}

impl<'a> ShowLessonsHandler<'a> {
    pub fn new(reader: &'a MemoryReader, cfg: &'a MemoryConfig) -> Self {
        Self { reader, cfg }
    }

    pub fn handle(&self, filter: &MemoryFilter) -> Result<Option<String>> {
        if !self.cfg.enabled {
            return Ok(None);
        }
        let all = self.reader.list(&Filter {
            kind: Some(MemoryKind::Lesson),
            project: None,
        })?;
        let applicable: Vec<Memory> = all
            .into_iter()
            .filter(|m| filter.admits(m.facts.project.as_deref()))
            .collect();
        Ok(render_lessons(
            &applicable,
            self.cfg.lessons_max_tokens,
            self.cfg.min_confidence,
        ))
    }
}

pub fn render_lessons(lessons: &[Memory], max_tokens: usize, min_confidence: u8) -> Option<String> {
    let (shown, below_floor): (Vec<&Memory>, Vec<&Memory>) = lessons
        .iter()
        .partition(|m| meets_confidence_floor(m.facts.origin, m.facts.confidence, min_confidence));
    if shown.is_empty() {
        return None;
    }
    let budget = max_tokens * 4;
    let mut ordered = shown;
    ordered.sort_by(|a, b| {
        b.facts
            .created
            .cmp(&a.facts.created)
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut lines: Vec<String> = Vec::new();
    let mut used = LESSONS_HEADER.len() + LESSONS_FOOTER.len();
    for m in &ordered {
        let scope = one_line(m.facts.project.as_deref().unwrap_or("global"));
        let line = escape_reserved_tags(&format!(
            "- [{} · {} · {scope} · {}] {}\n",
            m.id,
            ymd(m.facts.created),
            saved_by(m.facts.origin),
            one_line(&m.text)
        ));
        if used + line.len() > budget {
            break;
        }
        used += line.len();
        lines.push(line);
    }
    let omitted = ordered.len() - lines.len();
    let mut out = String::from(LESSONS_HEADER);
    for l in &lines {
        out.push_str(l);
    }
    if omitted > 0 {
        out.push_str(&format!(
            "({omitted} older lessons omitted; run `rhebok memory list --kind lesson`)\n"
        ));
    }
    if !below_floor.is_empty() {
        out.push_str(&format!(
            "({} lessons Claude saved below the min_confidence floor of {min_confidence} are not shown)\n",
            below_floor.len()
        ));
    }
    out.push_str(LESSONS_FOOTER);
    Some(out)
}
