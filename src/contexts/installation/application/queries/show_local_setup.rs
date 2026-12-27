use crate::contexts::installation::infrastructure::embed_setup::{self, LocalEmbed};
use std::path::Path;

pub fn show_local_setup(config_path: &Path) -> LocalEmbed {
    embed_setup::local(config_path)
}
