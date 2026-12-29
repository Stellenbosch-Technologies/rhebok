use crate::contexts::embedding::chat::{generate_reply, GenerateOpts};
use crate::contexts::memory::domain::error::{DistillModelMissing, SummaryCutOff};
use crate::shared::domain::config::Config;
use anyhow::{bail, Context, Result};

const NUM_CTX: u32 = 8192;

const NUM_PREDICT: u32 = 400;

const GENERATE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

pub struct SummaryModel<'a> {
    cfg: &'a Config,
}

impl<'a> SummaryModel<'a> {
    pub fn new(cfg: &'a Config) -> Self {
        Self { cfg }
    }

    pub fn reply(&self, prompt: &str) -> Result<String> {
        let client = reqwest::blocking::Client::builder()
            .timeout(GENERATE_TIMEOUT)
            .build()
            .context("build http client")?;
        let opts = GenerateOpts {
            num_predict: NUM_PREDICT,
            num_ctx: Some(NUM_CTX),
            keep_alive: "0".into(),
            temperature: 0.0,
        };
        let reply = generate_reply(
            &client,
            &self.cfg.embed.ollama_url,
            &self.cfg.memory.distill_model,
            prompt,
            &opts,
        )
        .map_err(|e| {
            if answered_not_found(&e) {
                e.context(DistillModelMissing {
                    model: self.cfg.memory.distill_model.clone(),
                })
            } else {
                e
            }
        })?;
        if reply.hit_token_limit {
            return Err(SummaryCutOff {
                model: self.cfg.memory.distill_model.clone(),
                limit: NUM_PREDICT,
            }
            .into());
        }
        if reply.text.trim().is_empty() && !reply.finished {
            bail!(
                "Ollama sent no answer from {}, so nothing was saved",
                self.cfg.memory.distill_model
            );
        }
        Ok(reply.text)
    }
}

pub fn is_connection_failure(e: &anyhow::Error) -> bool {
    answered_not_found(e)
        || e.chain().any(|c| {
            c.downcast_ref::<reqwest::Error>()
                .is_some_and(|r| r.is_connect() || r.is_timeout())
        })
}

fn answered_not_found(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        c.downcast_ref::<reqwest::Error>()
            .and_then(reqwest::Error::status)
            .is_some_and(|s| s == reqwest::StatusCode::NOT_FOUND)
    })
}
