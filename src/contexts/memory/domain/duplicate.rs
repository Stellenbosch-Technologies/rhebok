use super::memory::Memory;
use crate::shared::domain::memory_facts::MemoryKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    New,
    Replaces(Box<Memory>),
    DuplicateOf(String),
}

pub fn judge(
    existing: &[Memory],
    nearest: Option<Memory>,
    kind: MemoryKind,
    doc_id: &str,
    text: &str,
) -> Verdict {
    if let Some(same) = existing
        .iter()
        .find(|m| m.doc_id == doc_id && m.text == text)
    {
        return Verdict::DuplicateOf(same.id.clone());
    }
    match nearest.filter(|m| m.doc_id != doc_id) {
        Some(near) if kind == MemoryKind::Episode => Verdict::DuplicateOf(near.id),
        Some(near) => Verdict::Replaces(Box::new(near)),
        None => Verdict::New,
    }
}

pub fn over_cap(existing: &[Memory], net_growth: usize, max: usize) -> Vec<String> {
    let excess = (existing.len() + net_growth).saturating_sub(max);
    let mut episodes: Vec<&Memory> = existing
        .iter()
        .filter(|m| m.facts.kind == MemoryKind::Episode)
        .collect();
    episodes.sort_by_key(|m| m.facts.created);
    episodes
        .into_iter()
        .take(excess)
        .map(|m| m.doc_id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::domain::memory_facts::{MemoryFacts, Origin};

    fn memory(kind: MemoryKind, id: &str, created: i64) -> Memory {
        Memory {
            id: id.into(),
            uri: format!("memory://{}/{id}", kind.as_str()),
            doc_id: format!("doc-{id}"),
            title: id.into(),
            text: format!("the text of {id}"),
            facts: MemoryFacts {
                kind,
                created,
                project: None,
                origin: Origin::User,
                confidence: 100,
                session: None,
                source_hash: None,
                source_stamp: None,
            },
        }
    }

    #[test]
    fn the_same_text_under_the_same_id_is_a_duplicate_of_itself() {
        let saved = memory(MemoryKind::Lesson, "a", 1);
        let verdict = judge(
            std::slice::from_ref(&saved),
            None,
            MemoryKind::Lesson,
            "doc-a",
            "the text of a",
        );
        assert_eq!(verdict, Verdict::DuplicateOf("a".into()));
    }

    #[test]
    fn a_near_lesson_is_replaced_and_a_near_episode_is_kept() {
        let lesson = memory(MemoryKind::Lesson, "a", 1);
        assert_eq!(
            judge(&[], Some(lesson.clone()), MemoryKind::Lesson, "doc-b", "b"),
            Verdict::Replaces(Box::new(lesson))
        );
        let episode = memory(MemoryKind::Episode, "c", 1);
        assert_eq!(
            judge(&[], Some(episode), MemoryKind::Episode, "doc-d", "d"),
            Verdict::DuplicateOf("c".into())
        );
    }

    #[test]
    fn a_memory_nearest_to_itself_with_new_text_is_new() {
        let saved = memory(MemoryKind::Episode, "a", 1);
        let verdict = judge(
            std::slice::from_ref(&saved),
            Some(saved.clone()),
            MemoryKind::Episode,
            "doc-a",
            "a longer summary",
        );
        assert_eq!(verdict, Verdict::New);
    }

    #[test]
    fn only_the_oldest_episodes_over_the_cap_are_dropped() {
        let all = [
            memory(MemoryKind::Lesson, "lesson", 1),
            memory(MemoryKind::Episode, "newer", 3),
            memory(MemoryKind::Episode, "older", 2),
        ];
        assert_eq!(over_cap(&all, 0, 3), Vec::<String>::new());
        assert_eq!(over_cap(&all, 1, 3), ["doc-older"]);
        assert_eq!(over_cap(&all[..1], 5, 1), Vec::<String>::new());
    }
}
