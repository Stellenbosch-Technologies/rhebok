use crate::shared::domain::config::{EmbedConfig, KeepAlive};
use anyhow::Result;

const PROBE_CONTEXT: u32 = 4096;

pub fn chat_model_answers(cfg: &EmbedConfig) -> bool {
    let Ok(client) = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()
    else {
        return false;
    };
    let opts = GenerateOpts {
        num_predict: 1,
        num_ctx: Some(PROBE_CONTEXT),
        keep_alive: cfg.keep_alive.clone(),
        temperature: 0.0,
    };
    generate_reply(
        &client,
        &cfg.ollama_url,
        &cfg.enrich_model,
        "Reply with OK.",
        &opts,
    )
    .is_ok()
}

pub struct GenerateOpts {
    pub num_predict: u32,
    pub num_ctx: Option<u32>,
    pub keep_alive: KeepAlive,
    pub temperature: f32,
}

pub fn request_body(model: &str, prompt: &str, opts: &GenerateOpts) -> serde_json::Value {
    let mut options = serde_json::json!({
        "num_predict": opts.num_predict,
        "temperature": opts.temperature,
    });
    if let Some(ctx) = opts.num_ctx {
        options["num_ctx"] = serde_json::json!(ctx);
    }
    serde_json::json!({
        "model": model,
        "prompt": prompt,
        "stream": false,
        "keep_alive": opts.keep_alive,
        // Without this the thinking block consumes the whole 80-token budget and
        // the response comes back empty, so `enrich` takes its "blurb was blank"
        // path and contextual enrichment silently does nothing. Measured: empty
        // with thinking on, real text with it off.
        "think": false,
        "options": options,
    })
}

pub struct Generated {
    pub text: String,
    pub hit_token_limit: bool,
    pub finished: bool,
}

pub fn generate(
    client: &reqwest::blocking::Client,
    url: &str,
    model: &str,
    prompt: &str,
    opts: &GenerateOpts,
) -> Result<String> {
    generate_reply(client, url, model, prompt, opts).map(|g| g.text)
}

pub fn generate_reply(
    client: &reqwest::blocking::Client,
    url: &str,
    model: &str,
    prompt: &str,
    opts: &GenerateOpts,
) -> Result<Generated> {
    let resp: serde_json::Value = client
        .post(format!("{}/api/generate", url.trim_end_matches('/')))
        .json(&request_body(model, prompt, opts))
        .send()?
        .error_for_status()?
        .json()?;
    Ok(Generated {
        text: resp["response"].as_str().unwrap_or_default().to_string(),
        hit_token_limit: resp["done_reason"] == "length",
        finished: resp["done_reason"] == "stop",
    })
}
