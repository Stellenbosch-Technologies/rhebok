use crate::config::{EmbedConfig, KeepAlive};
use crate::model::{Chunk, Document, SourceType};
use anyhow::Result;

const SUMMARY_EXCERPT_CHARS: usize = 6000;

pub fn build_prompt(title: &str, doc_excerpt: &str, chunk: &str) -> String {
    format!(
        "Document: {title}\n\n<document>\n{doc_excerpt}\n</document>\n\n\
         Here is a chunk from that document:\n<chunk>\n{chunk}\n</chunk>\n\n\
         Write one or two short sentences that situate this chunk within the \
         document, so it can be found by search. Answer with the sentences only.",
    )
}

pub fn build_summary_prompt(title: &str, doc_excerpt: &str) -> String {
    format!(
        "Document: {title}\n\n<document>\n{doc_excerpt}\n</document>\n\n\
         Write two short sentences that say what this document is (for example \
         a textbook, a paper, an exam, a manual or an assignment), its subject, \
         and what it covers, so a chunk taken from anywhere in it can be found \
         by search. Answer with the sentences only.",
    )
}

pub struct Enriched {
    pub summarized: bool,
}

pub fn chat_model_available(cfg: &EmbedConfig) -> bool {
    let Ok(client) = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
    else {
        return false;
    };
    client
        .post(format!("{}/api/show", cfg.ollama_url.trim_end_matches('/')))
        .json(&serde_json::json!({ "model": cfg.enrich_model }))
        .send()
        .is_ok_and(|r| r.status().is_success())
}

pub struct Enricher {
    url: String,
    model: String,
    keep_alive: KeepAlive,
    contextual: bool,
    summarize_pdfs: bool,
    summaries_stopped: std::sync::Mutex<bool>,
    // `None` when both features are off, so a disabled feature never builds a
    // `reqwest::Client` it will not use, nor trips its `.expect()`.
    client: Option<reqwest::blocking::Client>,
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
    })
}

impl Enricher {
    pub fn new(cfg: &EmbedConfig) -> Self {
        Self {
            url: cfg.ollama_url.trim_end_matches('/').to_string(),
            model: cfg.enrich_model.clone(),
            keep_alive: cfg.keep_alive.clone(),
            contextual: cfg.contextual,
            summarize_pdfs: cfg.summarize_pdfs,
            summaries_stopped: std::sync::Mutex::new(false),
            client: (cfg.contextual || cfg.summarize_pdfs).then(|| {
                reqwest::blocking::Client::builder()
                    .timeout(std::time::Duration::from_secs(60))
                    .build()
                    .expect("build http client")
            }),
        }
    }

    pub fn enrich(&self, doc: &Document, chunks: &mut [Chunk]) -> Result<Enriched> {
        let Some(client) = self.client.as_ref() else {
            return Ok(Enriched { summarized: false });
        };
        if self.contextual {
            self.add_blurbs(client, doc, chunks);
        }
        let summarized = self.summarize_pdfs
            && doc.source_type == SourceType::Pdf
            && self.add_summary(client, doc, chunks);
        Ok(Enriched { summarized })
    }

    fn add_summary(
        &self,
        client: &reqwest::blocking::Client,
        doc: &Document,
        chunks: &mut [Chunk],
    ) -> bool {
        let mut stopped = self
            .summaries_stopped
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *stopped {
            return false;
        }
        let excerpt: String = doc.text.chars().take(SUMMARY_EXCERPT_CHARS).collect();
        let opts = GenerateOpts {
            num_predict: 120,
            num_ctx: Some(4096),
            keep_alive: self.keep_alive.clone(),
            temperature: 0.0,
        };
        let prompt = build_summary_prompt(&doc.title, &excerpt);
        match generate(client, &self.url, &self.model, &prompt, &opts) {
            Ok(summary) if !summary.trim().is_empty() => {
                for c in chunks.iter_mut() {
                    c.embed_text = format!("{}\n\n{}", summary.trim(), c.embed_text);
                }
                true
            }
            Ok(_) => {
                eprintln!(
                    "rhebok: {} came back with an empty summary; indexed without one",
                    doc.uri
                );
                true
            }
            Err(e) => {
                *stopped = true;
                eprintln!(
                    "rhebok: no summary for {} ({e:#}); no more PDFs are summarized in this run",
                    doc.uri
                );
                false
            }
        }
    }

    fn add_blurbs(&self, client: &reqwest::blocking::Client, doc: &Document, chunks: &mut [Chunk]) {
        // Cap the document excerpt so the prompt stays small on long PDFs.
        let excerpt: String = doc.text.chars().take(4000).collect();
        let opts = GenerateOpts {
            num_predict: 80,
            num_ctx: None,
            // Enrichment scores every chunk in a document, so without this the
            // model can unload between chunks and reload repeatedly.
            keep_alive: self.keep_alive.clone(),
            temperature: 0.0,
        };
        for c in chunks.iter_mut() {
            let prompt = build_prompt(&doc.title, &excerpt, &c.text);
            match generate(client, &self.url, &self.model, &prompt, &opts) {
                Ok(b) if !b.trim().is_empty() => {
                    c.embed_text = format!("{}\n\n{}", b.trim(), c.embed_text);
                }
                // A failed blurb costs quality, never correctness — keep indexing.
                _ => continue,
            }
        }
    }
}
