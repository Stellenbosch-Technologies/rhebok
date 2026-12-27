use crate::contexts::embedding::ollama::PrefixScheme;
use crate::contexts::embedding::{
    decode_vectors, retrying_transient, spawn_detached, Embedder, EndpointAnswered,
};
use crate::shared::domain::config::EmbedConfig;
use crate::shared::infrastructure::env_file::RemoteEmbed;
use crate::shared::infrastructure::index_paths::REMOTE_LOAD_MARKER;
use anyhow::{Context, Result};
use std::time::Duration;

pub struct OpenAiEmbedder {
    url: String,
    wire_model: String,
    stamped_model: String,
    token: Option<String>,
    scheme: PrefixScheme,
    dims: usize,
    batch: usize,
    client: reqwest::blocking::Client,
    query_client: reqwest::blocking::Client,
}

impl OpenAiEmbedder {
    pub fn new(cfg: &EmbedConfig, remote: &RemoteEmbed) -> Self {
        Self {
            url: remote.url.trim_end_matches('/').to_string(),
            wire_model: remote.model.clone(),
            stamped_model: cfg.model.clone(),
            token: remote.token.clone(),
            scheme: PrefixScheme::configured(cfg),
            dims: cfg.dimensions,
            batch: cfg.batch.max(1),
            client: reqwest::blocking::Client::builder()
                .timeout(std::time::Duration::from_secs(120))
                .build()
                .expect("build http client"),
            query_client: reqwest::blocking::Client::builder()
                .timeout(std::time::Duration::from_millis(4000))
                .build()
                .expect("build http client"),
        }
    }

    fn embed_endpoint(&self) -> String {
        format!("{}/v1/embeddings", self.url)
    }

    fn call_with(
        &self,
        client: &reqwest::blocking::Client,
        inputs: &[String],
    ) -> Result<Vec<Vec<f32>>> {
        let expected = inputs.len();
        let body = serde_json::json!({ "model": self.wire_model, "input": inputs });
        let request = client.post(self.embed_endpoint());
        let request = match &self.token {
            Some(token) => request.bearer_auth(token),
            None => request,
        };
        let resp = request.json(&body).send().map_err(|e| {
            let why = if e.is_timeout() {
                format!(
                    "{} did not answer in time — it may be busy or still loading its model",
                    self.url
                )
            } else if e.is_builder() {
                "RHEBOK_EMBED_TOKEN is not a valid header value — check it for a stray \
                     newline or control character"
                    .to_string()
            } else {
                format!("{} is unreachable", self.url)
            };
            anyhow::Error::new(e).context(why)
        })?;

        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            anyhow::bail!(
                "{} rejected the token from RHEBOK_EMBED_TOKEN ({status})",
                self.url
            );
        }
        if status == reqwest::StatusCode::BAD_REQUEST || status == reqwest::StatusCode::NOT_FOUND {
            anyhow::bail!(
                "{} rejected model `{}` ({status}) — check RHEBOK_EMBED_MODEL against the \
                 server's model list",
                self.url,
                self.wire_model
            );
        }
        if !status.is_success() {
            return Err(EndpointAnswered::new(
                status,
                format!("{} answered {status} to /v1/embeddings", self.url),
            )
            .into());
        }
        let resp: serde_json::Value = resp.json().with_context(|| {
            format!(
                "{} answered /v1/embeddings with something that is not JSON",
                self.url
            )
        })?;

        let items = resp["data"].as_array().context("response missing `data`")?;
        let mut rows: Vec<(usize, Vec<f32>)> = items
            .iter()
            .enumerate()
            .map(|(pos, item)| {
                let idx = item["index"].as_u64().map(|i| i as usize).unwrap_or(pos);
                let v = item["embedding"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_f64())
                            .map(|x| x as f32)
                            .collect()
                    })
                    .unwrap_or_default();
                (idx, v)
            })
            .collect();
        rows.sort_by_key(|(i, _)| *i);
        let indices: Vec<usize> = rows.iter().map(|(i, _)| *i).collect();
        anyhow::ensure!(
            indices.iter().enumerate().all(|(want, got)| want == *got),
            "the endpoint returned indices {indices:?} for {expected} inputs; \
             refusing to pair vectors with chunks by guesswork"
        );
        decode_vectors(
            rows.into_iter().map(|(_, v)| v).collect(),
            expected,
            self.dims,
        )
    }
}

impl Embedder for OpenAiEmbedder {
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let mut out = Vec::with_capacity(texts.len());
        let endpoint = self.embed_endpoint();
        for batch in texts.chunks(self.batch) {
            let inputs: Vec<String> = batch.iter().map(|t| self.scheme.doc(t)).collect();
            out.extend(retrying_transient(&endpoint, || {
                self.call_with(&self.client, &inputs)
            })?);
        }
        Ok(out)
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>> {
        self.call_with(&self.query_client, &[self.scheme.query(text)])?
            .pop()
            .context("empty embedding response")
    }

    fn warm(&self) -> Result<()> {
        let _ = self.call_with(&self.query_client, &["warm".to_string()]);
        Ok(())
    }

    fn model_id(&self) -> String {
        // The wire name is deliberately absent. This endpoint and local Ollama
        // serve the same weights: measured 2026-09-17, cosine 0.999647 /
        // 0.999634 / 0.999779 over three texts at 512 dims, against 0.15-0.83
        // for unrelated texts. Stamping the wire name would make check_model
        // demand a rebuild of an index whose vectors are already correct.
        format!("{}@{}+{}", self.stamped_model, self.dims, self.scheme.tag())
    }

    fn dimensions(&self) -> usize {
        self.dims
    }
}

pub(crate) const REMOTE_LOAD_WINDOW: Duration = Duration::from_secs(120);

pub(crate) fn spawn_remote_load(log: &std::path::Path) -> std::io::Result<Option<u32>> {
    spawn_detached(
        log,
        REMOTE_LOAD_MARKER,
        &["hook", "load"],
        REMOTE_LOAD_WINDOW,
    )
}
