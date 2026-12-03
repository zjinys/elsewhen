use super::{Tool, ToolContext};
use anyhow::{Result, ensure};
use serde_json::{Value, json};

pub(super) struct SearchConversations;
pub(super) struct ReadConversationTurns;
fn finish(mut result: Value, ctx: &ToolContext) -> Result<String> {
    if let Some((budget, model)) = ctx.runtime.result_budget {
        // Count the serialized result exactly. Remove complete search hits first;
        // a long anchor is shortened with accurate character continuation.
        while crate::ai::budget::text_tokens(model, &Value::String(result.to_string()).to_string())
            > budget
        {
            if let Some(hits) = result["directory_matches"].as_array_mut() {
                if hits.pop().is_some() {
                    result["omitted_by_budget"] = true.into();
                    update_search_cursor(&mut result);
                    continue;
                }
            }
            if let Some(hits) = result["matches"].as_array_mut() {
                if hits.pop().is_some() {
                    result["omitted_by_budget"] = true.into();
                    update_search_cursor(&mut result);
                    continue;
                }
            }
            if let Some(messages) = result["messages"].as_array_mut() {
                if messages.len() > 1 {
                    messages.pop();
                    result["omitted_by_budget"] = true.into();
                    continue;
                }
                if let Some(m) = messages.first_mut() {
                    let text = m["excerpt"].as_str().unwrap_or("");
                    let len = text.chars().count();
                    if len > 1 {
                        let short: String = text.chars().take(len / 2).collect();
                        let start = m["start_char"].as_u64().unwrap_or(0);
                        let end = start + short.chars().count() as u64;
                        let total = m["total_chars"].as_u64().unwrap_or(end);
                        m["excerpt"] = short.into();
                        m["end_char"] = end.into();
                        m["complete"] = false.into();
                        m["next_start_char"] = end.into();
                        m["unread_after"] = total.saturating_sub(end).into();
                        result["omitted_by_budget"] = true.into();
                        continue;
                    }
                }
            }
            let receipt =
                json!({"episodic_history":true,"status":"evidence_omitted_by_budget"}).to_string();
            anyhow::ensure!(
                crate::ai::budget::text_tokens(model, &Value::String(receipt.clone()).to_string())
                    <= budget,
                "history_result_budget_too_small"
            );
            return Ok(receipt);
        }
    }
    Ok(result.to_string())
}
fn update_search_cursor(result: &mut Value) {
    if let (Some(version), Some(start)) = (result["search_version"].as_str(), result["start_offset"].as_u64()) {
        let count = result["matches"].as_array().map_or(0, Vec::len)
            + result["directory_matches"].as_array().map_or(0, Vec::len);
        result["next_cursor"] = json!([version, start + count as u64]).to_string().into();
    }
}

impl Tool for SearchConversations {
    fn name(&self) -> &'static str {
        "search_conversations"
    }
    fn description(&self) -> &'static str {
        "按需搜索普通、目标和知识页历史讨论的原文。用关键词及最多3个同义/跨语言改写定位；返回角色、日期、回复关系、版本、索引覆盖与展开锚点。无命中不代表从未讨论，判断选择或否决前用 read_conversation_turns 核对上下文。"
    }
    fn parameters_schema(&self) -> Value {
        json!({"type":"object","properties":{"query":{"type":"string"},"alternate_queries":{"type":"array","maxItems":3,"items":{"type":"string"}},"conversation_ids":{"type":"array","maxItems":20,"items":{"type":"string"}},"from":{"type":"string","description":"包含时区的 RFC3339 起始时间"},"to":{"type":"string","description":"包含时区的 RFC3339 结束时间"},"limit":{"type":"integer","minimum":1,"maximum":20},"cursor":{"type":"string"}},"required":["query"],"additionalProperties":false})
    }
    fn run(&self, args: &Value, ctx: &ToolContext) -> Result<String> {
        finish(
            crate::ai::memory::episodic::search(ctx.store, ctx.conversation_id, args)?,
            ctx,
        )
    }
}
impl Tool for ReadConversationTurns {
    fn name(&self) -> &'static str {
        "read_conversation_turns"
    }
    fn description(&self) -> &'static str {
        "按 search_conversations 的会话、消息锚点和预期版本展开历史原文及真实回复/祖先关系；来源变化须重新搜索。角色和分支分别保留，不按相邻消息配对。超长消息用 next_start_char 和相同版本续读，before/after=0 只读锚点。历史不代表当前认可或执行授权。"
    }
    fn parameters_schema(&self) -> Value {
        json!({"type":"object","properties":{"conversation_id":{"type":"string"},"anchor_message_id":{"type":"string"},"expected_source_version":{"type":"string"},"before":{"type":"integer","minimum":0,"maximum":3},"after":{"type":"integer","minimum":0,"maximum":3},"start_char":{"type":"integer","minimum":0},"max_chars":{"type":"integer","minimum":1,"maximum":6000}},"required":["conversation_id","anchor_message_id","expected_source_version"],"additionalProperties":false})
    }
    fn run(&self, args: &Value, ctx: &ToolContext) -> Result<String> {
        ensure!(
            args["expected_source_version"]
                .as_str()
                .is_some_and(|s| !s.is_empty()),
            "version_required"
        );
        finish(
            crate::ai::memory::episodic::read(ctx.store, ctx.conversation_id, args)?,
            ctx,
        )
    }
}
