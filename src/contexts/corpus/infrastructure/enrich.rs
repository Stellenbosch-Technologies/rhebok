use crate::contexts::embedding::chat::{generate, generate_reply, GenerateOpts, Generated};
use crate::shared::domain::config::{EmbedConfig, KeepAlive};
use crate::shared::domain::model::{self, Chunk, Document};
use anyhow::Result;

const SUMMARY_EXCERPT_CHARS: usize = 6000;
const SUMMARY_CONTEXT: u32 = 4096;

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

fn whole_sentences(reply: &Generated) -> String {
    let text = reply.text.trim();
    if !reply.hit_token_limit {
        return text.to_string();
    }
    text.rfind(['.', '!', '?'])
        .map(|end| text[..=end].trim().to_string())
        .unwrap_or_default()
}

pub struct Enriched {
    pub summarized: bool,
}

pub struct Enricher {
    url: String,
    model: String,
    keep_alive: KeepAlive,
    contextual: bool,
    summaries: EmbedConfig,
    summaries_stopped: std::sync::atomic::AtomicBool,
    summary_failed: std::sync::atomic::AtomicBool,
    // `None` when `cfg.contextual` is false, and absence of the client IS the
    // disabled state (no separate `enabled` flag to drift out of sync).
    // Building a `reqwest::Client` a disabled feature will never use is
    // wasted work, and this also removes the `.expect()` panic path from a
    // constructor that a disabled feature should never be able to trip.
    client: Option<reqwest::blocking::Client>,
}

impl Enricher {
    pub fn new(cfg: &EmbedConfig) -> Self {
        Self {
            url: cfg.ollama_url.trim_end_matches('/').to_string(),
            model: cfg.enrich_model.clone(),
            keep_alive: cfg.keep_alive.clone(),
            contextual: cfg.contextual,
            summaries: cfg.clone(),
            summaries_stopped: std::sync::atomic::AtomicBool::new(false),
            summary_failed: std::sync::atomic::AtomicBool::new(false),
            client: (cfg.contextual || cfg.summarize_long_documents).then(|| {
                reqwest::blocking::Client::builder()
                    .timeout(std::time::Duration::from_secs(60))
                    .build()
                    .expect("build http client")
            }),
        }
    }

    pub fn summaries_failed(&self) -> bool {
        self.summary_failed
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn pause_summaries(&self) {
        self.summaries_stopped
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn enrich(&self, doc: &Document, chunks: &mut [Chunk]) -> Result<Enriched> {
        let Some(client) = self.client.as_ref() else {
            return Ok(Enriched { summarized: false });
        };
        if self.contextual {
            self.add_blurbs(client, doc, chunks);
        }
        let summarized = doc.source_type.can_carry_a_summary()
            && model::wants_a_summary(&self.summaries, chunks.len())
            && self.add_summary(client, doc, chunks);
        Ok(Enriched { summarized })
    }

    fn add_summary(
        &self,
        client: &reqwest::blocking::Client,
        doc: &Document,
        chunks: &mut [Chunk],
    ) -> bool {
        if self
            .summaries_stopped
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return false;
        }
        let excerpt: String = doc.text.chars().take(SUMMARY_EXCERPT_CHARS).collect();
        let opts = GenerateOpts {
            num_predict: 120,
            num_ctx: Some(SUMMARY_CONTEXT),
            keep_alive: self.keep_alive.clone(),
            temperature: 0.0,
        };
        let prompt = build_summary_prompt(&doc.title, &excerpt);
        match generate_reply(client, &self.url, &self.model, &prompt, &opts) {
            Ok(reply) => {
                let summary = whole_sentences(&reply);
                if summary.is_empty() {
                    eprintln!(
                        "rhebok: {} came back with no usable summary; indexed without one",
                        doc.uri
                    );
                } else {
                    for c in chunks.iter_mut() {
                        c.embed_text = format!("{summary}\n\n{}", c.embed_text);
                    }
                }
                true
            }
            Err(e) => {
                self.summary_failed
                    .store(true, std::sync::atomic::Ordering::SeqCst);
                self.pause_summaries();
                eprintln!(
                    "rhebok: no summary for {} ({e:#}); no more files are summarized in this run",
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
