use crate::contexts::corpus::chunk::Chunker;
use crate::contexts::corpus::ensure_model_matches;
use crate::contexts::embedding::Embedder;
use crate::shared::domain::config::Config;
use crate::shared::domain::model::{Chunk, Document};
use crate::shared::infrastructure::store::IndexWriter;
use anyhow::Result;
use std::collections::HashMap;

#[derive(Debug)]
pub struct MissingVector;

impl std::fmt::Display for MissingVector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the memory changed while its vectors were being prepared"
        )
    }
}

impl std::error::Error for MissingVector {}

pub struct EmbeddedMemory {
    document: Document,
    model_id: Option<String>,
    fresh: HashMap<String, Vec<f32>>,
}

impl EmbeddedMemory {
    pub fn embed(document: Document, embedder: &dyn Embedder) -> Result<Self> {
        let mut hashes = Vec::new();
        let mut texts = Vec::new();
        for chunk in chunks_of(&document) {
            let hash = Document::content_hash(&chunk.embed_text);
            if !hashes.contains(&hash) {
                hashes.push(hash);
                texts.push(chunk.embed_text);
            }
        }
        let vectors = embedder.embed_documents(&texts)?;
        anyhow::ensure!(
            vectors.len() == texts.len(),
            "embedding count mismatch: {} requested, {} returned",
            texts.len(),
            vectors.len()
        );
        Ok(Self {
            document,
            model_id: Some(embedder.model_id()),
            fresh: hashes.into_iter().zip(vectors).collect(),
        })
    }

    pub fn reusing_stored_vectors(document: Document) -> Self {
        Self {
            document,
            model_id: None,
            fresh: HashMap::new(),
        }
    }

    pub fn with_document(self, document: Document) -> Self {
        Self { document, ..self }
    }

    pub fn put(&self, store: &IndexWriter) -> Result<()> {
        if let Some(model_id) = &self.model_id {
            ensure_model_matches(store, model_id)?;
        }
        let stored = store.embeddings_by_hash(&self.document.id)?;
        let chunks = chunks_of(&self.document);
        let vectors = chunks
            .iter()
            .map(|chunk| {
                let hash = Document::content_hash(&chunk.embed_text);
                let vector = self.fresh.get(&hash).or_else(|| stored.get(&hash));
                vector.cloned().ok_or_else(|| MissingVector.into())
            })
            .collect::<Result<Vec<_>>>()?;
        store.upsert_document(&self.document)?;
        store.replace_chunks(&self.document.id, &chunks, &vectors)?;
        Ok(())
    }
}

fn chunks_of(document: &Document) -> Vec<Chunk> {
    let target = Config::default().embed.chunk_tokens.max(64);
    Chunker::new(target, target / 2).chunk(document)
}
