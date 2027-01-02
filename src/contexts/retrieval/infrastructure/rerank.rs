use crate::shared::domain::config::{RerankConfig, ScoreScale, Surface};
use crate::shared::domain::hit::Hit;
use crate::shared::domain::scores::Relevance;
use anyhow::{Context, Result};
use std::time::Duration;

const LONGEST_PASSAGE: usize = 2000;

pub struct Reranking {
    encoder: CrossEncoder,
    weight: f32,
    pub gate: f32,
}

impl Reranking {
    pub fn configured(cfg: &RerankConfig, surface: Surface) -> Option<Self> {
        cfg.is_on().then(|| Reranking {
            encoder: CrossEncoder::new(cfg),
            weight: cfg.weight,
            gate: cfg.threshold_for(surface),
        })
    }

    pub fn blend_into(&self, query: &str, hits: &mut [Hit], allowed: Duration) -> Result<()> {
        let passages: Vec<String> = hits.iter().map(passage).collect();
        let scores = self.encoder.score(query, &passages, allowed)?;
        for (hit, score) in hits.iter_mut().zip(scores) {
            let similarity = hit.relevance.value();
            hit.relevance = Relevance::new(similarity * (1.0 - self.weight) + score * self.weight);
        }
        Ok(())
    }
}

fn passage(hit: &Hit) -> String {
    let heading = if hit.heading_path.is_empty() {
        hit.title.clone()
    } else {
        format!("{} > {}", hit.title, hit.heading_path)
    };
    let text: String = hit.text.chars().take(LONGEST_PASSAGE).collect();
    format!("{heading}\n{text}")
}

pub struct CrossEncoder {
    url: String,
    model: String,
    scale: ScoreScale,
    client: reqwest::blocking::Client,
}

impl CrossEncoder {
    pub fn new(cfg: &RerankConfig) -> Self {
        CrossEncoder {
            url: cfg.url.trim().trim_end_matches('/').to_string(),
            model: cfg.model.clone(),
            scale: cfg.scale,
            client: reqwest::blocking::Client::new(),
        }
    }

    pub fn score(&self, query: &str, passages: &[String], allowed: Duration) -> Result<Vec<f32>> {
        let answer: serde_json::Value = self
            .client
            .post(format!("{}/v1/rerank", self.url))
            .timeout(allowed)
            .json(&serde_json::json!({
                "model": self.model,
                "query": query,
                "documents": passages,
                "top_n": passages.len(),
            }))
            .send()
            .and_then(|r| r.error_for_status())
            .with_context(|| format!("{} did not rerank", self.url))?
            .json()
            .with_context(|| format!("{} answered with something that is not JSON", self.url))?;
        let results = answer["results"]
            .as_array()
            .context("the reranker's answer has no `results`")?;
        let mut scores = vec![None; passages.len()];
        for result in results {
            let index = result["index"].as_u64().map(|i| i as usize);
            let score = result["relevance_score"].as_f64().map(|s| s as f32);
            if let (Some(place), Some(score)) = (index.and_then(|i| scores.get_mut(i)), score) {
                *place = Some(self.as_probability(score)?);
            }
        }
        scores
            .into_iter()
            .collect::<Option<Vec<f32>>>()
            .context("the reranker did not score every passage")
    }

    fn as_probability(&self, score: f32) -> Result<f32> {
        match self.scale {
            ScoreScale::Logit => Ok(1.0 / (1.0 + (-score).exp())),
            ScoreScale::Probability => {
                anyhow::ensure!(
                    (0.0..=1.0).contains(&score),
                    "the reranker scored {score}, outside 0 to 1; set scale = \"logit\" under [rerank]"
                );
                Ok(score)
            }
        }
    }
}
