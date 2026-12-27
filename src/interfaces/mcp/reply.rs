use rmcp::model::{CallToolResult, ContentBlock, JsonObject};
use rmcp::schemars;
use std::sync::Arc;

pub(super) fn reply<T: serde::Serialize>(text: String, structured: &T) -> CallToolResult {
    let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
    result.structured_content = serde_json::to_value(structured).ok();
    result
}

pub(crate) fn output_schema<T: schemars::JsonSchema + 'static>() -> Arc<JsonObject> {
    rmcp::handler::server::common::schema_for_output::<T>()
}
