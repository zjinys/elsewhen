//! 内容对话（圈式闲聊生成，实体平移）。
use super::*;
use crate::storage::Store;
use anyhow::{Context, Result};

/// 内容对话的一条临时消息（不入库）
#[derive(Debug, Clone)]
pub struct ContentChatMessage {
    pub role: String,
    pub content: String,
}
/// 针对一段抓取内容做一次性对话回复（不写库）。
/// 用于知识库导入前的临时讨论：上下文 = 基础角色设定 + 抓取内容（system）+ 临时消息历史。
/// 仍会记录 token 用量（conversation_id 为空，计入每日统计）。
pub fn generate_content_chat(
    content: &str,
    messages: &[ContentChatMessage],
    store: &Store,
) -> Result<String> {
    let user_messages = messages
        .iter()
        .filter(|m| m.role == "user")
        .collect::<Vec<_>>();
    let current = user_messages.last().map_or("", |m| m.content.as_str());
    let earlier = user_messages
        .iter()
        .take(user_messages.len().saturating_sub(1))
        .map(|m| m.content.clone())
        .collect::<Vec<_>>();
    let _scope = store.content_chat_prompt_scope(current, &earlier)?;
    let make_context = |material: &str| -> Result<Vec<ContextMessage>> {
        let mut context = vec![ContextMessage::new(
            "system",
            format!(
                "{}\n\n{}\n\n{}\n\n{}",
                store.prompt_for_run("chat.personal.policy")?,
                store.prompt_for_run("chat.fixed_contract")?,
                store.output_language_directive(true)?,
                store.render_execution_instruction(
                    "content_mentor",
                    &[("content", material.into())]
                )?,
            ),
        )];
        for m in messages {
            context.push(ContextMessage::new(&m.role, m.content.clone()));
        }

        Ok(context)
    };
    let (provider, name) = content_provider(store)?;
    let mut context = make_context(content)?;
    if !provider.fits_request(&context)? {
        let version = crate::storage::knowledge::content_hash(content);
        let fixed = make_context(&format!("source_sha256={version}"))?;
        if !provider.fits_request(&fixed)? {
            return Ok(format!(
                "{} [0..{}] source_sha256={version}",
                if store.run_language()?.response.locale == "en" {
                    "The question and conversation exceed the channel budget. Unread source range:"
                } else {
                    "提问与对话历史超过渠道容量。资料尚未读取，范围为"
                },
                content.chars().count()
            ));
        }
        let material =
            super::page_tasks::summarize_material_ranges(store, content, provider.as_ref(), &name)?;
        if !material.complete {
            return Ok(material.content);
        }
        let material = material.content;
        context = make_context(&format!("source_sha256={version}\n{material}"))?;
        if !provider.fits_request(&context)? {
            return Ok(format!(
                "{}\nsource_sha256={version}\n{material}",
                if store.run_language()?.response.locale == "en" {
                    "The combined material exceeds the answer budget. The generated range summaries follow; the overall conclusion remains unverified."
                } else {
                    "所有分段归纳合计超过回答窗口。以下为已生成的分段摘要，整体结论仍待核实。"
                }
            ));
        }
    }
    generate_content_reply(context, store, provider.as_ref(), &name)
}

/// Formatting preserves source language regardless of the chat response policy.
/// Only the application instruction language comes from the immutable bundle.
pub(crate) fn format_import_content(content: &str, store: &Store) -> Result<String> {
    if content.trim().is_empty() {
        return Err(crate::user_error::UserError::required("content").into());
    }
    let _scope = store.import_format_prompt_scope()?;
    let context = vec![
        ContextMessage::new(
            "system",
            store.render_execution_instruction("import_format", &[])?,
        ),
        ContextMessage::new("user", content),
    ];
    let (provider, name) = content_provider(store)?;
    generate_content_reply(context, store, provider.as_ref(), &name)
}

fn content_provider(store: &Store) -> Result<(Box<dyn super::provider::AiProvider>, String)> {
    let ai_config = store
        .active_ai_provider_config()?
        .context("No active AI provider configuration")?;
    let capacity = crate::ai::capacity::RequestCapacity::for_config(&ai_config)?;
    let provider = super::provider::configured_provider(
        store,
        &ai_config,
        Some(crate::ai::budget::chat_output_for_window(
            &ai_config.model,
            capacity.window,
        )),
    )?;

    Ok((provider, ai_config.name))
}

fn generate_content_reply(
    context: Vec<ContextMessage>,
    store: &Store,
    provider: &dyn super::provider::AiProvider,
    name: &str,
) -> Result<String> {
    let _scope = super::generation::ExecutionScope::enter(store);
    let reply = super::generation::request(store, provider, name, context, None)?;
    if let Some(usage) = &reply.usage {
        store.record_token_usage(
            None,
            i64::try_from(usage.prompt_tokens)?,
            i64::try_from(usage.completion_tokens)?,
            i64::try_from(usage.total_tokens)?,
            reply.model.as_deref(),
        )?;
    }

    // 单轮直答没有 agent 循环兜底：模型若夹带工具协议文本，至少不能原样漏给用户。
    Ok(strip_tool_protocol_residue(&reply.content))
}
/// 从确认/否定判断中剥掉所有噪音字符（空白、引号、括号、标点），只留中文/字母。
/// 注意：不能只剥两端——「不用了，先放着」这类整句里夹着标点也必须清理。
pub(crate) fn trim_noise(s: &str) -> String {
    s.trim()
        .chars()
        .filter(|c| {
            !(c.is_whitespace()
                || "，。！？～~.,!?;:；：、()（）[]【】{}「」『』“”‘’\"'《》〈〉·…—-—　"
                    .contains(*c))
        })
        .collect()
}
/// 对「规则/写操作」的肯定确认词（宽容：多余的标点/引号/语气尾字都不影响识别）
pub(crate) fn is_confirmation(text: &str) -> bool {
    let t = trim_noise(text).to_lowercase();
    if t.is_empty() {
        return false;
    }
    const WORDS: &[&str] = &[
        "yes",
        "yeah",
        "yep",
        "okay",
        "sure",
        "agreed",
        "confirm",
        "goahead",
        "好",
        "好的",
        "好呀",
        "好啊",
        "好嘞",
        "好哒",
        "嗯",
        "嗯嗯",
        "可以",
        "可以啊",
        "行",
        "行吧",
        "行啊",
        "没问题",
        "同意",
        "当然",
        "当然可以",
        "记下",
        "记下来",
        "记",
        "加上",
        "加",
        "ok",
        "是",
        "是的",
        "就这么办",
        "就这样",
        "确认",
        "确认了",
        "保存",
        "存",
    ];
    if WORDS.contains(&t.as_str()) {
        return true;
    }
    // 语气尾字：允许确认词后跟≤2个语气字（如「好」「好的」「好的呀」）
    const TAIL: [char; 16] = [
        '了', '吧', '啊', '呀', '哦', '噢', '嘛', '哈', '哒', '嘞', '嗯', '啦', '哟', '呗', '的',
        '好',
    ];
    for &w in WORDS {
        if let Some(rest) = t.strip_prefix(w) {
            let rest_chars: Vec<char> = rest.chars().collect();
            if rest_chars.len() <= 2
                && rest_chars.iter().all(|c| TAIL.contains(c))
                && t.chars().count() <= 5
            {
                return true;
            }
        }
    }
    // This classifier only helps interpret follow-ups; it never authorizes
    // writes. Extra semantic words (including negation) are not confirmations.
    false
}
/// 明确的拒绝/否定词：用于丢弃待确认项。
/// 只认「整句就是拒绝」的短句，普通消息一律不算拒绝（宁肯保留，不误删草稿）。
pub(crate) fn is_declination(text: &str) -> bool {
    let t = trim_noise(text).to_lowercase();
    if t.is_empty() {
        return false;
    }
    const WORDS: &[&str] = &[
        "no",
        "nope",
        "cancel",
        "notnow",
        "nevermind",
        "dont",
        "donot",
        "dontsave",
        "donotsave",
        "leaveit",
        "不",
        "不用",
        "不用了",
        "算了",
        "算了吧",
        "不了",
        "不需要",
        "不需要了",
        "不要",
        "不要了",
        "没必要",
        "先不用",
        "先不",
        "先别",
        "暂不",
        "放着",
        "先放着",
        "以后再说",
        "不存",
        "取消",
        "不行",
        "不弄",
        "删掉",
    ];
    if WORDS.contains(&t.as_str()) {
        return true;
    }
    // 整体很短 + 以否定词开头 → 视为拒绝（如「不用记」「先别存」）
    t.chars().count() <= 6
        && WORDS
            .iter()
            .any(|w| !w.is_ascii() && w.chars().count() >= 2 && t.starts_with(w))
}
/// Read-only review context. Natural language never authorizes a write.
pub(crate) fn pending_review_context(
    store: &Store,
    conversation_id: &str,
) -> Result<Option<ContextMessage>> {
    let pending = store.list_chat_proposals(Some(conversation_id), 0, 20)?;
    let receipts = store.list_chat_decisions(Some(conversation_id), 0, 5)?;
    if pending.is_empty() && receipts.is_empty() {
        return Ok(None);
    }
    let data = serde_json::json!({
        "pending": pending.iter().map(|p| serde_json::json!({"kind":p.kind,"id":p.id,"action":p.action})).collect::<Vec<_>>(),
        "past_decisions": receipts.iter().map(|r| serde_json::json!({"action":r.action,"status":r.status,"result":r.result.chars().take(400).collect::<String>()})).collect::<Vec<_>>(),
    });
    Ok(Some(ContextMessage::new(
        "system",
        store.render_execution_instruction("review_context", &[("data", data.to_string())])?,
    )))
}
/// 解析 assistant 回复中的规则提议：返回（展示给用户的消息内容，提议的规则文本）。
/// AI 按 system 提示在末尾另起一行输出 `[规则提议]xxx`。
/// 这里剥离标记、以友好提示呈现给用户，规则文本由调用方暂存为待确认规则。
/// 规则提议解析结果：规则原文 + AI 提取的语义内核（可选）。
pub(crate) struct RuleProposal {
    pub rule: String,
    pub essence: Option<String>,
}

pub(crate) fn parse_rule_proposal(content: &str) -> (String, Option<RuleProposal>) {
    const MARKER: &str = "[规则提议]";
    const ESSENCE_MARKER: &str = "[规则本质]";
    let Some(idx) = content.find(MARKER) else {
        return (content.to_string(), None);
    };
    let after = &content[idx + MARKER.len()..];
    let rule = after.lines().next().unwrap_or("").trim().to_string();
    if rule.is_empty() {
        return (content.to_string(), None);
    }
    // 可选的 essence 行：紧跟在规则提议行之后
    let essence = after
        .lines()
        .nth(1)
        .and_then(|line| line.trim().strip_prefix(ESSENCE_MARKER))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    // 从消息中移除提议所在行（含可选的 essence 行）
    let line_start = content[..idx].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let mut line_end = content[idx..]
        .find('\n')
        .map(|i| i + idx + 1)
        .unwrap_or(content.len());
    // 如果下一行是 essence 行，也一并移除
    if essence.is_some() {
        if let Some(next_nl) = content[line_end..].find('\n') {
            line_end += next_nl + 1;
        } else {
            line_end = content.len();
        }
    }
    let mut cleaned = String::with_capacity(content.len());
    cleaned.push_str(&content[..line_start]);
    cleaned.push_str(&content[line_end..]);
    let cleaned = cleaned.trim().to_string();
    let hint = format!("（建议沉淀成一条个人规则：「{rule}」—— 在审阅卡点击接受即可加入规则库）");
    let proposal = RuleProposal { rule, essence };
    if cleaned.is_empty() {
        (hint, Some(proposal))
    } else {
        (format!("{cleaned}\n\n{hint}"), Some(proposal))
    }
}
