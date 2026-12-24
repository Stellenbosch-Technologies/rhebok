use toml_edit::Item;

#[derive(Debug, Clone, Default)]
pub struct Patch {
    pub set: Vec<(String, Item)>,
    pub unset: Vec<String>,
}
