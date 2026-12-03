//! Every registered or dynamic tool uses the same durable result envelope.
//! Successful bodies remain in tool exchanges and can be read by exact range.
use super::ToolRegistry;

pub(crate) fn receipt(id: &str, basis: &str, chars: usize, outcome: &str) -> String {
    serde_json::json!({
        "status":"result_saved_requires_read",
        "outcome":outcome,
        "source":"tool_exchange",
        "message_id":id,
        "content_hash":basis,
        "total_chars":chars,
        "read_tool":"read_conversation_history",
        "notice":"完整结果已保存，当前未提供正文；必须分页回读才能据此回答。"
    })
    .to_string()
}

#[derive(Debug)]
pub(crate) struct ResultContract {
    pub minimum_success: usize,
    pub minimum_error: usize,
    pub minimum_receipt: usize,
    pub read_tool: &'static str,
}

impl ResultContract {
    pub(crate) fn minimum(&self) -> usize {
        self.minimum_success.max(self.minimum_error).max(self.minimum_receipt)
    }
}

impl ToolRegistry {
    pub(crate) fn result_contract(&self, name: &str, model: &str) -> ResultContract {
        let envelope = receipt(&"0".repeat(36), &"0".repeat(64), usize::MAX,
            "pending_approval_or_external_result");
        let serialized = serde_json::json!(envelope).to_string();
        // Byte length bounds arbitrary UUID/hash tokenization, including models
        // whose tokenizer is unavailable locally.
        let minimum_receipt = crate::ai::budget::text_tokens(model, &serialized).max(serialized.len());
        let error = serde_json::json!({"status":"unconfirmed","error":"Recoverable"}).to_string();
        let minimum_error = crate::ai::budget::text_tokens(model, &serde_json::json!(error).to_string());
        ResultContract {
            minimum_success: self.get(name).map_or(0, |tool| tool.minimum_result_tokens()),
            minimum_error,
            minimum_receipt,
            read_tool: "read_conversation_history",
        }
    }
}
