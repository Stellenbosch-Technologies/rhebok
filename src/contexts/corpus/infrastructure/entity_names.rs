use crate::contexts::corpus::domain::entities::{match_names, rarest_of, NameIndex};
use crate::shared::infrastructure::pack;

impl NameIndex for pack::entities::Reader {
    fn lookup(&self, key: &str) -> Option<u32> {
        pack::entities::Reader::lookup(self, key)
    }

    fn has_key_starting_with(&self, prefix: &str) -> bool {
        pack::entities::Reader::has_key_starting_with(self, prefix)
    }
}

pub fn match_entities(pack: &pack::Pack, query: &str) -> Vec<u32> {
    match pack.entities() {
        Some(names) => rarest_of(match_names(query, names), |entity| {
            pack.entity_row_count(entity).ok()
        }),
        None => Vec::new(),
    }
}
