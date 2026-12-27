use crate::contexts::installation::infrastructure::update::{self, Outcome, UpdateOpts};
use anyhow::Result;

pub fn update_rhebok(opts: &UpdateOpts) -> Result<Outcome> {
    update::run(opts)
}
