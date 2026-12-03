//! Keep short progress questions attached to the preceding request, and report
//! actual results when a model cannot finish. This is not a background task queue.

use super::{ContextMessage, ToolResultMsg, future_promise_detected};
use crate::storage::Store;
use anyhow::Result;

#[cfg(test)]
pub(crate) const FINAL_ANSWER_NUDGE: &str = "本轮必须向用户交付最终答复，不再调用工具或提出新动作。根据已经得到的结果说明：做完了什么、什么尚未完成、哪些草稿等待确认。需要生成文字时现在给出正文。不得只说我去做、稍等或稍后回复；结束这条回复后没有后台任务替你继续。没有可用结果时坦诚说明原任务尚未完成，保留原要求，不要要求用户重发，也不要把模型空回复等内部错误当作答复。";

#[derive(Debug)]
pub(crate) struct FollowUp {
    pub request: String,
    pub additional_queries: Vec<String>,
    previous_reply: String,
    pub unresolved: bool,
    pub request_started_at: Option<chrono::DateTime<chrono::Utc>>,
}

pub(super) fn is_progress_question(text: &str) -> bool {
    let t = text.trim();
    if !t.is_empty()
        && t.chars()
            .all(|c| c.is_whitespace() || matches!(c, '?' | '？'))
    {
        return true;
    }
    super::english::progress_question(t)
        || matches!(
            t.trim_end_matches(['?', '？', '!', '！', '。', '.', ' ']),
            "怎么样了"
                | "现在怎么样了"
                | "进展如何"
                | "进度如何"
                | "什么情况"
                | "好了没"
                | "好了没有"
                | "好了吗"
                | "搞定了吗"
                | "做完了吗"
                | "处理好了吗"
                | "处理完了吗"
                | "有结果了吗"
                | "结果呢"
                | "然后呢"
                | "怎么没回复"
                | "怎么没有回复"
                | "还在吗"
                | "继续"
                | "继续吧"
        )
}

fn interrupted_reply(text: &str) -> bool {
    super::english::empty_failure(text)
        || super::english::incomplete_reply(text)
        || future_promise_detected(text)
        || unhelpful_failure_reply(text)
        || [
            "模型没有返回内容",
            "这次没能生成回复",
            "刚才没能生成回复",
            "还没有交付可用结果",
            "这件事还没有完成",
            // 2026-10-18 事故 P1-A：诚实失败消息是失败说明，不是交付；
            // 它之后追问进展必须判定为「还没完成」并衔接原任务。
            "这一轮还没有完成",
        ]
        .iter()
        .any(|s| text.contains(s))
}

pub(crate) fn unhelpful_failure_reply(text: &str) -> bool {
    let text = text.trim();
    super::english::empty_failure(text)
        || text.chars().count() <= 180
            && ["抱歉", "对不起", "模型", "这次", "刚才"]
                .iter()
                .any(|prefix| text.starts_with(prefix))
            && [
                "模型没有返回内容",
                "模型返回了空",
                "模型回复了空",
                "模型返回空",
                "没能生成回复",
            ]
            .iter()
            .any(|phrase| text.contains(phrase))
}

impl FollowUp {
    pub fn load(store: &Store, conversation_id: &str) -> Result<Option<Self>> {
        let messages = store.list_messages(conversation_id)?;
        let Some(latest) = messages.iter().rposition(|m| m.role == "user") else {
            return Ok(None);
        };
        let correction = source_correction(&messages[latest].content);
        if !is_progress_question(&messages[latest].content) && correction.is_empty() {
            return Ok(None);
        }
        let history = &messages[..latest];
        let ordinary_request = history.iter().rposition(|m| {
            m.role == "user"
                && !is_progress_question(&m.content)
                && source_correction(&m.content).is_empty()
                && !super::is_confirmation(&m.content)
        });
        // A delivered background result explicitly names its original input.
        // A title correction following that reply belongs to the result, even
        // when ordinary chat ran while the background task was processing.
        let delivered_request = (!correction.is_empty())
            .then(|| history.last())
            .flatten()
            .filter(|m| m.role == "assistant" && m.kind == "background_result")
            .and_then(|reply| reply.input_message_id.as_ref())
            .and_then(|input| {
                history
                    .iter()
                    .position(|message| &message.id == input && message.role == "user")
            });
        let Some(request_index) = delivered_request.or(ordinary_request) else {
            return Ok(None);
        };
        let request = &history[request_index];
        if super::is_declination(&request.content) {
            return Ok(None);
        }
        if !correction.is_empty()
            && !["知识库", "知识页", "knowledge base", "wiki"]
                .iter()
                .any(|term| request.content.to_lowercase().contains(term))
        {
            return Ok(None);
        }
        let additional_queries = messages[request_index + 1..=latest]
            .iter()
            .filter(|message| message.role == "user")
            .flat_map(|message| source_correction(&message.content))
            .take(3)
            .collect::<Vec<_>>();
        let previous_reply = history[request_index + 1..]
            .iter()
            .rfind(|m| m.role == "assistant")
            .map(|m| m.content.clone())
            .unwrap_or_default();
        let request_started_at = chrono::DateTime::parse_from_rfc3339(&request.created_at)
            .ok()
            .map(|t| t.with_timezone(&chrono::Utc));
        let unverified_completion = if super::write_claim_detected(&previous_reply) {
            !matches!(
                super::verify_claimed_writes(
                    store,
                    conversation_id,
                    &super::extract_claimed_titles(&previous_reply),
                    request_started_at.unwrap_or_else(chrono::Utc::now)
                )?,
                super::ClaimVerdict::Clean
            )
        } else {
            false
        };
        Ok(Some(Self {
            request: request.content.clone(),
            additional_queries,
            unresolved: !correction.is_empty()
                || previous_reply.is_empty()
                || interrupted_reply(&previous_reply)
                || unverified_completion,
            previous_reply,
            request_started_at,
        }))
    }

    pub fn context(&self, store: &Store, has_pending: bool) -> Result<ContextMessage> {
        // Quote stored messages as data; neither the old promise nor the question
        // counts as confirmation of a write.
        let data = serde_json::json!({
            "original_request": excerpt(&self.request, 5000),
            "additional_source_queries": self.additional_queries,
            "previous_reply": excerpt(&self.previous_reply, 1600),
            "previous_reply_incomplete": self.unresolved,
            "has_pending_confirmation": has_pending,
        });
        Ok(ContextMessage::new(
            "system",
            store.render_execution_instruction("followup", &[("data", data.to_string())])?,
        ))
    }
}

/// Explicit title corrections augment the nearest request. An intervening
/// cancellation or unrelated user request remains the boundary.
fn source_correction(text: &str) -> Vec<String> {
    if !["漏", "相关", "这篇", "那篇", "算不算"]
        .iter()
        .any(|term| text.contains(term))
    {
        return vec![];
    }
    text.split('《')
        .skip(1)
        .filter_map(|part| part.split_once('》'))
        .map(|(title, _)| title.trim())
        .filter(|title| !title.is_empty() && title.chars().count() <= 300)
        .map(str::to_owned)
        .take(3)
        .collect()
}

pub(super) fn excerpt(text: &str, limit: usize) -> String {
    let mut result: String = text.chars().take(limit).collect();
    if text.chars().count() > limit {
        result.push_str("…（节选）");
    }
    result
}

/// 事故 2026-10-18 P1-A：兜底只允许两种形态。
/// ① 用户显式追问进展（FollowUp 命中）：可以把已知结果作为材料汇报；
/// ② 自动触发（模型没给出答复/运行失败）：只产出诚实失败消息，
///    工具检索结果一律不进用户消息流（留在 run 记录中，待 reports 侧栏承接），
///    否则就像事故里那样，知识库 dump 被当成回答，失败真相被淹没。
pub(crate) fn progress_fallback(
    store: &Store,
    conversation_id: &str,
    context: &[ContextMessage],
    results: &[ToolResultMsg],
    failure: Option<&str>,
) -> Result<String> {
    let followup = FollowUp::load(store, conversation_id)?;
    if followup.is_none() {
        let default_reason = store.render_reply_instruction("generation_failed", &[])?;
        return failure_reply(
            store,
            conversation_id,
            context,
            failure.unwrap_or(&default_reason),
        );
    }
    let request = followup
        .as_ref()
        .map(|f| f.request.as_str())
        .or_else(|| {
            context
                .iter()
                .rfind(|m| m.role == "user")
                .map(|m| m.content.as_str())
        })
        .unwrap_or("");
    let task = store.render_reply_instruction("task", &[("request", excerpt(request, 100))])?;
    let mut parts = Vec::new();

    if let Some(summary) = confirmed_write_summary(context) {
        parts.push(store.render_reply_instruction(
            "confirmed_result",
            &[("task", task.clone()), ("result", excerpt(&summary, 2000))],
        )?);
    }
    if let Some(data) = context.iter().rev().find(|m| {
        m.role == "system"
            && (m.content.starts_with("（本机数据直查：")
                || m.content.starts_with("[Local data query:"))
    }) {
        if let Some((_, body)) = data.content.split_once('\n') {
            parts.push(store.render_reply_instruction(
                "query_result",
                &[("task", task.clone()), ("result", excerpt(body, 2000))],
            )?);
        }
    }

    let pending = store.pending_actions_for_conversation(conversation_id)?;
    if let Some(notice) = pending_notice(store, &pending)? {
        parts.push(notice);
    }

    // Real tool output can be useful even when the final model response fails.
    // Only an explicit progress question may see it (see doc above); an automatic
    // trigger never gets here.
    for result in results.iter().rev().take(3).rev() {
        if !result.success {
            parts.push(store.render_reply_instruction(
                "step_failed",
                &[("reason", excerpt(&result.content, 400))],
            )?);
        } else if pending.is_empty() {
            parts.push(store.render_reply_instruction(
                "available_result",
                &[("result", readable_result(store, result)?)],
            )?);
        }
    }
    if !parts.is_empty() {
        return Ok(parts.join("\n\n"));
    }
    if let Some(followup) = followup.filter(|f| !f.unresolved) {
        return store.render_reply_instruction(
            "previous_reply",
            &[
                ("task", task),
                ("reply", excerpt(&followup.previous_reply, 1600)),
            ],
        );
    }
    store.render_reply_instruction("unfinished", &[("task", task)])
}

fn pending_notice(
    store: &Store,
    pending: &[crate::storage::PendingAction],
) -> Result<Option<String>> {
    if pending.is_empty() {
        return Ok(None);
    }
    let mut drafts = Vec::new();
    let default_title = store.render_reply_instruction("pending_action", &[])?;
    for action in pending.iter().take(3) {
        let args: serde_json::Value = serde_json::from_str(&action.args_json).unwrap_or_default();
        let title = args
            .get("title")
            .or_else(|| args.get("project_name"))
            .and_then(|v| v.as_str())
            .unwrap_or(&default_title);
        let preview = args
            .get("content_md")
            .and_then(|v| v.as_str())
            .map(|s| format!("\n{}", excerpt(s, 1200)))
            .unwrap_or_default();
        drafts.push(store.render_reply_instruction(
            "draft_preview",
            &[("title", excerpt(title, 100)), ("preview", preview)],
        )?);
    }
    Ok(Some(store.render_reply_instruction(
        "pending_notice",
        &[
            ("count", pending.len().to_string()),
            ("drafts", drafts.join("\n\n")),
        ],
    )?))
}

/// 最近的未交付请求：若最新一条用户输入本身是新请求就取它（点名的是「现在
///这个问题」）；若是追问/确认，则回到造成它的那个原请求，并检查其后的助手
///消息是否只留下了预告（promised）。与 FollowUp::load 同一扫描口径。
/// 返回 `was_confirmation`：最新输入是确认词（如「保存」）——失败说明
/// 必须说「确认的保存没有生效」，不能套「问题还挂着说继续」的模板
/// （2026-11-02 事故：用户回复「保存」，兑底消息却点名上一个问题让他说继续）。
fn pending_request(store: &Store, conversation_id: &str) -> Result<Option<(String, bool, bool)>> {
    let messages = store.list_messages(conversation_id)?;
    let Some(latest) = messages.iter().rposition(|m| m.role == "user") else {
        return Ok(None);
    };
    let latest_text = messages[latest].content.clone();
    if super::is_declination(&latest_text) {
        return Ok(None);
    }
    if is_progress_question(&latest_text) || super::is_confirmation(&latest_text) {
        // 追问/确认不是新任务：回到造成它的那个原请求。
        let was_confirmation = super::is_confirmation(&latest_text);
        let Some(request_index) = messages[..latest].iter().rposition(|m| {
            m.role == "user"
                && !is_progress_question(&m.content)
                && !super::is_confirmation(&m.content)
        }) else {
            return Ok(None);
        };
        if super::is_declination(&messages[request_index].content) {
            return Ok(None);
        }
        let promised = messages[request_index + 1..latest]
            .iter()
            .any(|m| m.role == "assistant" && future_promise_detected(&m.content));
        return Ok(Some((
            messages[request_index].content.clone(),
            promised,
            was_confirmation,
        )));
    }
    Ok(Some((latest_text, false, false)))
}

/// 诚实的失败消息（2026-10-18 事故 P1-A/P1-B）。点名原请求、给出失败原因，
/// 若此前有承诺则承认没有做到——绝不声称完成，也绝不把工具结果当成回答。
pub(super) fn failure_reply(
    store: &Store,
    conversation_id: &str,
    context: &[ContextMessage],
    reason: &str,
) -> Result<String> {
    let mut parts = Vec::new();
    // 用户已确认且已执行的写操作：如实汇报执行结果——这是承诺的兑现，
    // 不算顶包；只剩没生成的补充说明，不能反过来说「还没完成」。
    if let Some(summary) = confirmed_write_summary(context) {
        let request = pending_request(store, conversation_id)?
            .map(|(r, _, _)| r)
            .or_else(|| {
                context
                    .iter()
                    .rev()
                    .find(|m| m.role == "user")
                    .map(|m| m.content.clone())
            })
            .unwrap_or(store.render_reply_instruction("previous_request", &[])?);
        let task =
            store.render_reply_instruction("task", &[("request", excerpt(&request, 100))])?;
        parts.push(store.render_reply_instruction(
            "confirmed_result",
            &[("task", task), ("result", excerpt(&summary, 2000))],
        )?);
        return Ok(parts.join("\n\n"));
    }
    let (mut request, mut promised, was_confirmation) =
        match pending_request(store, conversation_id)? {
            Some((request, promised, was_confirmation)) => {
                (Some(request), promised, was_confirmation)
            }
            None => (None, false, false),
        };
    // 库里还没有本轮输入时（测试/边缘路径），退回 context 的最新用户消息。
    let context_request = context
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .map(|m| m.content.clone());
    if request.is_none() {
        request = context_request;
    }
    // 正在进行的这轮内部也可能已出现过预告；失败说明必须承认它没兑现。
    if !promised {
        promised = context
            .iter()
            .any(|m| m.role == "assistant" && future_promise_detected(&m.content));
    }
    match request {
        Some(request) => {
            if was_confirmation && !promised {
                // 确认词失败且此前无预告：措辞贴着「确认的操作没生效」走，
                // 不套「问题还挂着说继续」的模板（2026-11-02 事故）。
                // 若此前有预告（promised），仍走下方模板承认没做到。
                parts.push(store.render_reply_instruction(
                    "confirmation_failed",
                    &[
                        ("reason", reason.into()),
                        ("request", excerpt(&request, 100)),
                    ],
                )?);
            } else {
                let task = store
                    .render_reply_instruction("task", &[("request", excerpt(&request, 120))])?;
                let promise = if promised {
                    store.render_reply_instruction("promise_unfulfilled", &[])?
                } else {
                    String::new()
                };
                parts.push(store.render_reply_instruction(
                    "failure",
                    &[
                        ("task", task),
                        ("reason", reason.into()),
                        ("promise", promise),
                    ],
                )?);
            }
        }
        None => {
            parts.push(store.render_reply_instruction(
                "failure_without_request",
                &[("reason", reason.into())],
            )?)
        }
    }
    if let Some(notice) = pending_notice(
        store,
        &store.pending_actions_for_conversation(conversation_id)?,
    )? {
        parts.push(notice);
    }
    if !was_confirmation || promised {
        parts.push(store.render_reply_instruction("continue_hint", &[])?);
    }
    Ok(parts.join("\n\n"))
}

/// 上下文里最近一条「已确认写操作的执行结果」内部记录（若存在）。
fn confirmed_write_summary(context: &[ContextMessage]) -> Option<String> {
    context
        .iter()
        .rev()
        .filter(|m| m.role == "system")
        .find_map(|m| {
            m.content
                .strip_prefix("（内部记录）你刚才提议的写操作已被用户确认，执行结果如下：\n")
                .map(str::to_string)
        })
}

/// run 级失败（budget/生成错误）落终态时写入对话流的诚实失败消息；
/// 由 generation 侧在 finish_chat_run 之后追加，挂在本轮输入上，
/// 让「请求没被回答」在消息流里可见（事故 2026-10-18 的沉默与顶包都源于此）。
pub(crate) fn failure_notice(store: &Store, conversation_id: &str, reason: &str) -> Result<String> {
    failure_reply(store, conversation_id, &[], reason)
}

fn readable_result(store: &Store, result: &ToolResultMsg) -> Result<String> {
    if result.call_name == "synthesize_knowledge" {
        // 合成结果的候选页不带摘录，可读的内容是逐字证据：按页面标题列出引文。
        if let Ok(data) = serde_json::from_str::<serde_json::Value>(&result.content) {
            let title = |slug: &str| {
                data["knowledge_candidates"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|page| page["page_slug"] == slug)
                    .and_then(|page| page["title"].as_str())
                    .unwrap_or(slug)
                    .to_string()
            };
            let found: Vec<String> = data["evidence"]
                .as_array()
                .into_iter()
                .flatten()
                .take(6)
                .filter_map(|item| {
                    let slug = item["page_slug"].as_str()?;
                    Some(format!(
                        "{} [[kb:{slug}]]\n{}",
                        title(slug),
                        excerpt(item["quote"].as_str()?, 300)
                    ))
                })
                .collect();
            if !found.is_empty() {
                return Ok(found.join("\n\n"));
            }

            // Current synthesis results carry a compact summary tree and source
            // index instead of verbatim evidence, so feeding the result back
            // into the conversation must honor that contract. Keep legacy
            // evidence support above for persisted tool results from older runs.
            let summary = data["knowledge_summary_tree"]["summary"]
                .as_str()
                .filter(|summary| !summary.trim().is_empty());
            if let Some(summary) = summary {
                if data.get("knowledge_summary_constraints").is_some() {
                    return crate::knowledge::answer_check::append_source_qualifications(
                        &format!("生成摘要（仅当前入选资料）：\n{summary}"),
                        std::slice::from_ref(&result.content),
                        false,
                    );
                }
                let sources: Vec<String> = data["knowledge_summary_tree"]["source_pages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(6)
                    .filter_map(|page| {
                        let slug = page["page_slug"].as_str()?;
                        Some(format!("{} [[kb:{slug}]]", title(slug)))
                    })
                    .collect();
                let source_list = if sources.is_empty() {
                    String::new()
                } else {
                    format!("\n\n参考知识页：{}", sources.join("；"))
                };
                return Ok(format!("{summary}{source_list}"));
            }
            return store.render_reply_instruction("no_material", &[]);
        }
    }
    if matches!(
        result.call_name.as_str(),
        "get_wiki_page" | "search_knowledge_base"
    ) {
        if let Ok(data) = serde_json::from_str::<serde_json::Value>(&result.content) {
            let mut found = Vec::new();
            for page in data["knowledge_candidates"]
                .as_array()
                .into_iter()
                .flatten()
                .take(3)
            {
                if let (Some(slug), Some(title), Some(body)) = (
                    page["page_slug"].as_str(),
                    page["title"].as_str(),
                    page["excerpt"].as_str(),
                ) {
                    found.push(format!("{title} [[kb:{slug}]]\n{}", excerpt(body, 400)));
                }
            }
            if let Some(page) = data.get("unverified_page") {
                found.push(format!(
                    "{}\n{}\n{}",
                    page["title"]
                        .as_str()
                        .unwrap_or(&store.render_reply_instruction("page", &[])?),
                    page["notice"]
                        .as_str()
                        .unwrap_or(&store.render_reply_instruction("unverified", &[])?),
                    excerpt(page["content_md"].as_str().unwrap_or(""), 700)
                ));
            }
            for event in data["events"].as_array().into_iter().flatten().take(3) {
                if let Some(body) = event["excerpt"].as_str() {
                    found.push(store.render_reply_instruction(
                        "existing_record",
                        &[("body", excerpt(body, 200))],
                    )?);
                }
            }
            return if found.is_empty() {
                store.render_reply_instruction("no_material", &[])
            } else {
                Ok(found.join("\n\n"))
            };
        }
    }
    Ok(excerpt(&result.content, 1600))
}

#[cfg(test)]
mod synthesis_result_tests {
    use super::*;

    #[test]
    fn compact_synthesis_summary_is_used_as_continuity_context() {
        let path = std::env::temp_dir().join(format!(
            "elsewhen-synthesis-continuity-{}.db",
            uuid::Uuid::new_v4()
        ));
        let store = Store::open(&path).unwrap();
        let result = ToolResultMsg {
            exchange_id: None,
            id: "call-1".into(),
            call_name: "synthesize_knowledge".into(),
            content: serde_json::json!({
                "knowledge_candidates":[{"page_slug":"xiaohongshu/growth","title":"涨粉方法"}],
                "knowledge_summary_tree":{
                    "summary":"先明确目标人群，再用连续内容验证选题。",
                    "source_pages":[{"page_slug":"xiaohongshu/growth"}]
                }
            })
            .to_string(),
            success: true,
            error_kind: None,
        };

        let readable = readable_result(&store, &result).unwrap();
        assert!(readable.contains("先明确目标人群"));
        assert!(readable.contains("涨粉方法 [[kb:xiaohongshu/growth]]"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn summary_tree_continuity_keeps_source_specific_conditions_and_disagreement() {
        let path = std::env::temp_dir().join(format!(
            "summary-tree-continuity-{}.db",
            uuid::Uuid::new_v4()
        ));
        let store = Store::open(&path).unwrap();
        let result=ToolResultMsg{exchange_id:None,id:"call".into(),call_name:"synthesize_knowledge".into(),success:true,error_kind:None,
            content:serde_json::json!({"knowledge_candidates":[{"page_slug":"a","title":"案例A"},{"page_slug":"b","title":"案例B"}],
                "knowledge_summary_tree":{"summary":"生成步骤：先验证受众，再复盘。","source_slugs":["a","b"]},
                "knowledge_summary_constraints":[{"field":"conditions","text":"仅在周末发布","source_slugs":["a"]},
                    {"field":"disagreements","text":"作者B主张每日发布，与A不同","source_slugs":["b"]}]}).to_string()};
        let readable = readable_result(&store, &result).unwrap();
        assert!(readable.contains("生成摘要（仅当前入选资料）"));
        assert!(readable.contains("《案例A》 [[kb:a]]：仅在周末发布"));
        assert!(readable.contains("《案例B》 [[kb:b]]：作者B主张每日发布，与A不同"));
        assert!(!readable.contains("全部原文"));
        let _ = std::fs::remove_file(path);
    }
}
