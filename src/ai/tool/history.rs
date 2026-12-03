//! Read-only access to exact chat originals; summaries are never citations.
use super::dispatch::arg_str;
use super::{Tool, ToolContext};
use anyhow::{Result, ensure};
use serde_json::{Value, json};

fn offset(args: &Value, key: &str, default: usize) -> Result<usize> {
    match args.get(key) {
        None => Ok(default),
        Some(value) => {
            let number = value
                .as_u64()
                .ok_or_else(|| anyhow::anyhow!("{key} 必须为非负整数"))?;
            Ok(usize::try_from(number)?)
        }
    }
}

pub(super) fn fit_excerpt(mut value: Value, ctx: &ToolContext) -> Result<String> {
    loop {
        let serialized = value.to_string();
        if ctx.runtime.result_budget.is_none_or(|(budget, model)| {
            crate::ai::budget::text_tokens(model, &json!(serialized).to_string()) <= budget
        }) {
            return Ok(serialized);
        }
        let text = value["text"].as_str().unwrap_or_default();
        let count = text.chars().count();
        ensure!(count > 1, "history_excerpt_budget_insufficient");
        let text: String = text.chars().take(count / 2).collect();
        let end = value["start_char"].as_u64().unwrap_or(0) + text.chars().count() as u64;
        value["text"] = text.into();
        value["end_char"] = end.into();
        value["has_more"] = (end < value["total_chars"].as_u64().unwrap_or(end)).into();
    }
}

pub(super) struct ReadHistoryTool;
impl Tool for ReadHistoryTool {
    fn name(&self) -> &'static str {
        "read_conversation_history"
    }
    fn description(&self) -> &'static str {
        "按消息身份分页回读当前会话的精确原文，校验本次运行版本。需要原话或精确数字时使用；历史摘要不能代替原文。"
    }
    fn parameters_schema(&self) -> Value {
        json!({"type":"object","properties":{"message_id":{"type":"string"},"source":{"type":"string","enum":["message","tool_exchange"]},"start_char":{"type":"integer","minimum":0},"max_chars":{"type":"integer","minimum":1,"maximum":2400}},"required":["message_id"],"additionalProperties":false})
    }
    fn run(&self, args: &Value, ctx: &ToolContext) -> Result<String> {
        let id = arg_str(args, "message_id")?;
        let count = offset(args, "max_chars", 1200)?;
        ensure!(
            (1..=2400).contains(&count),
            "原文回读长度必须为1至2400个字符"
        );
        if args.get("source").and_then(Value::as_str) == Some("tool_exchange") {
            ensure!(
                ctx.store.tool_exchange_visible(ctx.conversation_id, &id)?,
                "工具交换不在当前运行可见范围"
            );
            let exchange = ctx
                .store
                .completed_tool_exchange(ctx.conversation_id, &id)?;
            let start = offset(args, "start_char", 0)?;
            let total = exchange.content.chars().count();
            ensure!(start <= total, "工具结果读取范围无效");
            let text: String = exchange.content.chars().skip(start).take(count).collect();
            let end = start + text.chars().count();
            return fit_excerpt(
                json!({"source":"tool_exchange","message_id":id,"content_hash":exchange.basis,"start_char":start,"end_char":end,"total_chars":total,"has_more":end<total,"text":text}),
                ctx,
            );
        }
        fit_excerpt(
            serde_json::to_value(&ctx.store.read_conversation_history_excerpt(
                ctx.conversation_id,
                &id,
                offset(args, "start_char", 0)?,
                count,
            )?)?,
            ctx,
        )
    }
}

pub(super) struct SummarySpansTool;
impl Tool for SummarySpansTool {
    fn name(&self) -> &'static str {
        "list_summary_history"
    }
    fn description(&self) -> &'static str {
        "分页列出当前摘要覆盖的原始消息身份和字符范围，再用 read_conversation_history 回读所需原文。"
    }
    fn parameters_schema(&self) -> Value {
        json!({"type":"object","properties":{"summary_id":{"type":"string"},"offset":{"type":"integer","minimum":0}},"required":["summary_id"],"additionalProperties":false})
    }
    fn run(&self, args: &Value, ctx: &ToolContext) -> Result<String> {
        let id = arg_str(args, "summary_id")?;
        let start = offset(args, "offset", 0)?;
        let mut spans = ctx
            .store
            .summary_history_spans(ctx.conversation_id, &id, start, 32)?;
        let mut has_more = spans.len() == 32;
        loop {
            let result =
                json!({"spans":spans,"next_offset":start + spans.len(),"may_have_more":has_more})
                    .to_string();
            if ctx.runtime.result_budget.is_none_or(|(budget, model)| {
                crate::ai::budget::text_tokens(model, &json!(result).to_string()) <= budget
            }) {
                return Ok(result);
            }
            ensure!(spans.len() > 1, "summary_history_budget_insufficient");
            spans.pop();
            has_more = true;
        }
    }
}
