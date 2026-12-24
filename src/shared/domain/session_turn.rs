#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnPart {
    Typed(String),
    Tool(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionTurn {
    pub role: String,
    pub parts: Vec<TurnPart>,
}

impl SessionTurn {
    pub fn new(role: &str, parts: Vec<TurnPart>) -> Self {
        Self {
            role: role.to_string(),
            parts,
        }
    }

    pub fn text(&self) -> String {
        joined_text(&self.parts)
    }

    pub fn typed_parts(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().filter_map(|part| match part {
            TurnPart::Typed(text) => Some(text.as_str()),
            TurnPart::Tool(_) => None,
        })
    }
}

impl TurnPart {
    pub fn text(&self) -> &str {
        match self {
            TurnPart::Typed(text) | TurnPart::Tool(text) => text,
        }
    }
}

pub fn joined_text(parts: &[TurnPart]) -> String {
    let texts: Vec<&str> = parts.iter().map(TurnPart::text).collect();
    texts.join("\n")
}
