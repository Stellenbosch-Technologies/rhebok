use super::hit::Hit;
use super::lifecycle::Lifecycle;
use super::scores::{FusionScore, Relevance};

pub struct HitBuilder(Hit);

impl HitBuilder {
    pub fn new(chunk_id: &str) -> Self {
        Self(Hit {
            chunk_id: chunk_id.into(),
            doc_id: format!("doc-of-{chunk_id}"),
            text: format!("body of {chunk_id}"),
            heading_path: String::new(),
            uri: format!("file:///{chunk_id}.md"),
            title: chunk_id.into(),
            page_no: None,
            score: FusionScore::default(),
            relevance: Relevance::UNMEASURED,
            source_type: "markdown".into(),
            inbound: 0,
            lifecycle: Lifecycle::default(),
            last_used: None,
            memory: None,
            mount: None,
            superseded_by: None,
        })
    }

    pub fn doc_id(mut self, doc_id: &str) -> Self {
        self.0.doc_id = doc_id.into();
        self
    }

    pub fn uri(mut self, uri: &str) -> Self {
        self.0.uri = uri.into();
        self
    }

    pub fn title(mut self, title: &str) -> Self {
        self.0.title = title.into();
        self
    }

    pub fn heading(mut self, heading_path: &str) -> Self {
        self.0.heading_path = heading_path.into();
        self
    }

    pub fn text(mut self, text: &str) -> Self {
        self.0.text = text.into();
        self
    }

    pub fn source_type(mut self, source_type: &str) -> Self {
        self.0.source_type = source_type.into();
        self
    }

    pub fn relevance(mut self, similarity: f32) -> Self {
        self.0.relevance = Relevance::new(similarity);
        self
    }

    pub fn score(mut self, rank_value: f32) -> Self {
        self.0.score = FusionScore::new(rank_value);
        self
    }

    pub fn build(self) -> Hit {
        self.0
    }
}
