use crate::contexts::embedding::{self, Embedder};
use anyhow::Result;

pub static PUBLISH_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub struct CountingEmbedder;
impl Embedder for CountingEmbedder {
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        Ok(texts.iter().map(|t| fake_vec(t)).collect())
    }
    fn embed_query(&self, text: &str) -> Result<Vec<f32>> {
        Ok(fake_vec(text))
    }
    fn warm(&self) -> Result<()> {
        Ok(())
    }
    fn model_id(&self) -> String {
        "fake@4".into()
    }
    fn dimensions(&self) -> usize {
        4
    }
}

fn fake_vec(s: &str) -> Vec<f32> {
    let b = s.as_bytes();
    let v: Vec<f32> = (0..4)
        .map(|i| b.iter().skip(i).step_by(4).map(|x| *x as f32).sum())
        .collect();
    embedding::normalize(v)
}
