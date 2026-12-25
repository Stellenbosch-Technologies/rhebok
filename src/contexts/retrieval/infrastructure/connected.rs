use crate::contexts::retrieval::infrastructure::retriever::measured;
use crate::contexts::retrieval::rare::RareTerms;
use crate::contexts::retrieval::{Retriever, StageReport};
use crate::shared::domain::hit::Hit;
use anyhow::Result;

const MAX_CONNECTED: usize = 3;

#[derive(Debug, Clone)]
pub struct Connected {
    pub hit: Hit,
    pub via_title: String,
}

impl Retriever {
    pub fn connected_notes(&self, results: &[Hit], report: &StageReport) -> Result<Vec<Connected>> {
        let Some(pack) = self.pack() else {
            return Ok(Vec::new());
        };
        let own: Vec<&Hit> = results
            .iter()
            .filter(|h| h.memory.is_none() && h.mount.is_none())
            .collect();
        if own.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<&str> = own.iter().map(|h| h.chunk_id.as_str()).collect();
        let mut via = std::collections::HashMap::new();
        let mut hits = Vec::new();
        for (record, relevance, result) in
            pack.linked_notes(&ids, &report.query_vector, self.scope())?
        {
            via.insert(record.chunk_id.clone(), own[result].title.clone());
            hits.push(measured(record, relevance));
        }
        self.weight_and_order(&mut hits, &RareTerms::none());
        hits.truncate(MAX_CONNECTED);
        Ok(hits
            .into_iter()
            .map(|hit| Connected {
                via_title: via[&hit.chunk_id].clone(),
                hit,
            })
            .collect())
    }
}
