use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Injector {
    #[default]
    Mod,
    Command,
    Off,
}

impl Injector {
    pub fn as_str(self) -> &'static str {
        match self {
            Injector::Mod => "mod",
            Injector::Command => "command",
            Injector::Off => "off",
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Injector::Mod => {
                "mod (the rhebok-prehook mod injects; the command hook takes over in any \
                 session the mod is not running in)"
            }
            Injector::Command => "command (the classic UserPromptSubmit hook injects)",
            Injector::Off => "off (nothing is injected into prompts)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusStyle {
    #[default]
    Counts,
    Glyph,
    Words,
}

impl StatusStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            StatusStyle::Counts => "counts",
            StatusStyle::Glyph => "glyph",
            StatusStyle::Words => "words",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PrehookConfig {
    #[serde(default)]
    pub injector: Injector,
    #[serde(default)]
    pub status: StatusStyle,
}
