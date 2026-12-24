use super::memory::{MAX_TEXT_CHARS, MIN_TEXT_CHARS};
use crate::config::Config;
use crate::shared::domain::memory_facts::Origin;

pub const DISABLED: &str = "memory is disabled in config ([memory] enabled = false)";

pub fn meets_confidence_floor(origin: Origin, confidence: u8, floor: u8) -> bool {
    origin != Origin::Claude || confidence >= floor
}

pub fn accepted_text(
    cfg: &Config,
    text: &str,
    origin: Origin,
    confidence: u8,
) -> Result<String, String> {
    if !cfg.memory.enabled {
        return Err(DISABLED.into());
    }
    let text = text.trim().to_string();
    let chars = text.chars().count();
    if !(MIN_TEXT_CHARS..=MAX_TEXT_CHARS).contains(&chars) {
        return Err(format!(
            "a memory must be {MIN_TEXT_CHARS} to {MAX_TEXT_CHARS} characters, this one is {chars}"
        ));
    }
    if !meets_confidence_floor(origin, confidence, cfg.memory.min_confidence) {
        return Err(format!(
            "confidence {confidence} is below the {} floor for memories Claude writes on its own",
            cfg.memory.min_confidence
        ));
    }
    Ok(text)
}

pub fn saved_by(origin: Origin) -> &'static str {
    match origin {
        Origin::User => "saved by the user",
        Origin::Claude => "saved by Claude",
        Origin::Distill => "distilled from a session",
    }
}
