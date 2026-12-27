use anyhow::{bail, Context as _, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const PROJECT_KEYS: &[&str] = &[
    "roots", "include", "exclude", "memories", "imports", "slices",
];

pub const SLICE_KEYS: &[&str] = &["include", "exclude"];

pub const SLICE_FILE: &str = "slice.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryScope {
    #[default]
    Both,
    Project,
    Global,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SliceConfig {
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectConfig {
    #[serde(default)]
    pub roots: Vec<PathBuf>,
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub memories: MemoryScope,
    #[serde(default)]
    pub imports: Vec<String>,
    #[serde(default)]
    pub slices: BTreeMap<String, SliceConfig>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MountConfig {
    pub path: PathBuf,
}

#[derive(Debug, Clone)]
pub enum Rule {
    Uri(globset::GlobMatcher),
    Tag(String),
    Type(String),
    Agent(String),
}

pub const AGENTS: &[&str] = &["claude", "codex"];

impl Rule {
    pub fn parse(text: &str) -> Result<Rule> {
        let text = text.trim();
        if let Some(tag) = text.strip_prefix("tag:") {
            return non_empty(tag, text).map(|t| Rule::Tag(t.to_string()));
        }
        if let Some(kind) = text.strip_prefix("type:") {
            return non_empty(kind, text).map(|t| Rule::Type(t.to_string()));
        }
        if let Some(agent) = text.strip_prefix("agent:") {
            if !AGENTS.contains(&agent) {
                bail!("`{text}`: agent must be one of {}", AGENTS.join(", "));
            }
            return Ok(Rule::Agent(agent.to_string()));
        }
        if !text.contains("://") {
            bail!(
                "`{text}` is not a rule: write a URI glob (`file:///notes/**`), \
                 `tag:<tag>`, `type:<source type>` or `agent:claude|codex`"
            );
        }
        let glob = globset::GlobBuilder::new(&expand_uri_tilde(text))
            .literal_separator(true)
            .build()
            .with_context(|| format!("`{text}` is not a valid glob"))?;
        Ok(Rule::Uri(glob.compile_matcher()))
    }
}

fn non_empty<'a>(value: &'a str, whole: &str) -> Result<&'a str> {
    if value.trim().is_empty() {
        bail!("`{whole}` names nothing after the colon");
    }
    Ok(value.trim())
}

fn expand_uri_tilde(uri: &str) -> String {
    let Some(rest) = uri.strip_prefix("file://~") else {
        return uri.to_string();
    };
    let home = directories::BaseDirs::new()
        .map(|b| b.home_dir().to_string_lossy().into_owned())
        .unwrap_or_default();
    format!("file://{home}{rest}")
}

fn rule_errors(prefix: &str, rules: &[String], out: &mut Vec<String>) {
    for rule in rules {
        if let Err(e) = Rule::parse(rule) {
            out.push(format!("{prefix}: {e:#}"));
        }
    }
}

pub fn validate_rules(prefix: &str, include: &[String], exclude: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    rule_errors(&format!("{prefix}.include"), include, &mut out);
    rule_errors(&format!("{prefix}.exclude"), exclude, &mut out);
    out
}
