use super::{extract_patterns, Mention};
use crate::shared::domain::config::Config;
use crate::shared::domain::model::SourceType;

pub const PATTERNS_ID: &str = "patterns/1";

pub struct Extractor;

impl Extractor {
    pub fn from_config(_: &Config) -> Extractor {
        Extractor
    }

    pub fn configured_id(&self) -> String {
        PATTERNS_ID.to_string()
    }

    pub fn extract(&self, text: &str, source: SourceType) -> Vec<Mention> {
        if !is_prose(source) {
            return Vec::new();
        }
        extract_patterns(text)
    }
}

fn is_prose(source: SourceType) -> bool {
    match source {
        SourceType::Markdown | SourceType::Pdf | SourceType::Web => true,
        SourceType::Transcript | SourceType::Memory => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROSE: &str = "Ticket ABC-123 was raised by Acme Corp about example.com.";

    fn extractor() -> Extractor {
        let mut cfg = Config::default();
        cfg.entities.enabled = true;
        Extractor::from_config(&cfg)
    }

    #[test]
    fn a_transcript_or_memory_yields_no_mentions() {
        let extractor = extractor();
        assert!(!extractor.extract(PROSE, SourceType::Markdown).is_empty());
        assert_eq!(extractor.extract(PROSE, SourceType::Transcript), vec![]);
        assert_eq!(extractor.extract(PROSE, SourceType::Memory), vec![]);
    }

    #[test]
    fn prose_sources_get_the_pattern_mentions() {
        let extractor = extractor();
        for source in [SourceType::Markdown, SourceType::Pdf, SourceType::Web] {
            assert_eq!(extractor.extract(PROSE, source), extract_patterns(PROSE));
        }
    }

    #[test]
    fn the_extractor_id_is_stable() {
        assert_eq!(extractor().configured_id(), "patterns/1");
    }
}
