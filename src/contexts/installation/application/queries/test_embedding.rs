use crate::contexts::installation::infrastructure::embed_setup::{self, EmbedTest};
use std::path::Path;

pub fn test_embedding(config_path: &Path) -> EmbedTest {
    embed_setup::test(config_path)
}
