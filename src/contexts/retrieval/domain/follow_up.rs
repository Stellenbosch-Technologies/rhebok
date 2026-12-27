#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FollowUp {
    RecordUsage(Vec<String>),
    StartOllama,
    LoadRemoteModel { failure: String },
}
