//! A single request boundary counts serialized input, tools and output reserve.
//! Known tokenizer families use local BPE; other models use a per-character-class
//! heuristic that is deliberately high (see `heuristic_tokens`; measured accuracy
//! in `budget/accuracy.rs`). Neither guesses a proxy's real model window.
use anyhow::Result;
use serde_json::Value;

#[cfg(test)]
mod accuracy;
#[cfg(test)]
#[path = "budget/context_overflow_tests.rs"]
mod context_overflow_tests;
#[cfg(test)]
mod exchange_tests;
mod exchanges;
mod report;
#[cfg(test)]
#[path = "budget/tests.rs"]
mod tests;
#[cfg(test)]
#[path = "budget/tool_result_prune_tests.rs"]
mod tool_result_prune_tests;
use super::memory::{
    ContextSegment, OmissionPolicy, SegmentOrigin, SegmentPurpose, SelectionOmission,
};
pub use report::{BudgetReport, SegmentBudget};

#[derive(Debug)]
pub struct RequestBudgetError(pub String);

impl std::fmt::Display for RequestBudgetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RequestBudgetError {}

/// 早期工具结果的占位文本（P1 上下文管理：保留最近 3 次，旧的换占位）。
/// 工具结果是可再生内容——重新调用即可取回；对白模型要自明发生了什么。
pub(crate) const PRUNED_TOOL_RESULT_PLACEHOLDER: &str =
    "[此前的工具结果已因上下文预算省略；如当前回答依赖其中的信息，请重新调用相应工具。]";

fn readonly_tool_receipt(
    messages: &[Value],
    tool_index: usize,
    readonly_tools: &std::collections::HashSet<String>,
) -> Option<String> {
    let id = messages.get(tool_index)?.get("tool_call_id")?.as_str()?;
    let call = messages[..tool_index].iter().rev().find_map(|message| {
        (message["role"].as_str() == Some("assistant"))
            .then(|| message["tool_calls"].as_array())
            .flatten()
            .and_then(|calls| calls.iter().find(|call| call["id"] == id))
            .cloned()
    })?;
    let name = call["function"]["name"].as_str()?;
    let readonly = readonly_tools.contains(name);
    readonly.then(|| {
        let content = messages[tool_index]["content"].as_str().unwrap_or_default();
        let chars = content.chars().count();
        let result: Value = serde_json::from_str(content).unwrap_or(Value::Null);
        let arguments: Value = call["function"]["arguments"]
            .as_str()
            .and_then(|value| serde_json::from_str(value).ok())
            .unwrap_or(Value::Null);
        let mut sources = Vec::new();
        for key in ["slug", "page_slug", "url"] {
            if let Some(source) = arguments[key].as_str()
                && !source.trim().is_empty()
            {
                sources.push(source.trim().chars().take(120).collect::<String>());
            }
        }
        let mut hashes = Vec::new();
        collect_receipt_metadata(&result, &mut sources, &mut hashes, 0);
        sources.dedup();
        hashes.dedup();
        let sources = if sources.is_empty() {
            "未知".to_string()
        } else {
            sources.into_iter().take(5).collect::<Vec<_>>().join(",")
        };
        let hashes = if hashes.is_empty() {
            "不可用".to_string()
        } else {
            hashes.into_iter().take(5).collect::<Vec<_>>().join(",")
        };
        format!("【只读工具 {name} 结果已省略；原版本可重取性未核实；来源={sources}；原始内容约 {chars} 字；content_hash={hashes}。重新调用得到的是新结果，不能替代历史依据。】")
    })
}

fn collect_receipt_metadata(
    value: &Value,
    sources: &mut Vec<String>,
    hashes: &mut Vec<String>,
    depth: usize,
) {
    if depth > 12 {
        return;
    }
    match value {
        Value::Object(object) => {
            for (key, value) in object {
                if let Some(text) = value.as_str().filter(|text| !text.trim().is_empty()) {
                    if matches!(key.as_str(), "slug" | "page_slug" | "url") {
                        sources.push(text.trim().chars().take(120).collect());
                    } else if matches!(key.as_str(), "content_hash" | "contentHash") {
                        hashes.push(text.trim().chars().take(80).collect());
                    }
                }
                collect_receipt_metadata(value, sources, hashes, depth + 1);
            }
        }
        Value::Array(values) => {
            for value in values {
                collect_receipt_metadata(value, sources, hashes, depth + 1);
            }
        }
        _ => {}
    }
}

/// 服务端"输入超长"的识别：各家网关话术不同，匹配 code 与 message 文本
/// （吸收 AIcove isContextOverflow 表；200/2xx 显然不算）。
/// 只在明确的客户端错误码上发表意见，避免把网络错误误判成超长。
pub(crate) fn is_context_overflow(status: u16, body: &Value) -> bool {
    if !matches!(status, 400 | 413 | 422) {
        return false;
    }
    let code = body["error"]["code"].as_str().unwrap_or("");
    let message = body["error"]["message"]
        .as_str()
        // 有的网关把整个 error 放成字符串，或把说明放平级 message 字段
        .or_else(|| body["error"].as_str())
        .or_else(|| body["message"].as_str())
        .unwrap_or("");
    let code = code.to_ascii_lowercase();
    let message = message.to_ascii_lowercase();
    code.contains("context_length_exceeded")
        || [
            "maximum context length",
            "prompt is too long",
            "input token limit",
            "input tokens exceed",
            "too many tokens",
            "exceeds the context",
            "context window exceeded",
            "上下文超限",
            "上下文过长",
            "上下文长度超过",
        ]
        .iter()
        .any(|needle| message.contains(needle))
}

pub(crate) fn validate_context_exchanges(messages: &[super::memory::ContextMessage]) -> Result<()> {
    let exchanges: Vec<_> = messages
        .iter()
        .map(exchanges::MessageExchange::from_context)
        .collect();
    exchanges::validate(&exchanges)
}

pub(crate) fn input_limit(window: usize, output: usize) -> Result<usize> {
    let margin = (window / 20).clamp(256, 4096);
    if output == 0 || output >= window.saturating_sub(margin) {
        return Err(RequestBudgetError(
            "模型输出预留大于上下文窗口，请调整 Provider 的上下文窗口或输出上限".into(),
        )
        .into());
    }
    Ok(window - output - margin)
}

pub(crate) fn recent_turn_start(
    messages: impl Iterator<Item = (usize, bool, usize)>,
    input_budget: usize,
) -> Option<usize> {
    let mut turns = Vec::<(usize, usize)>::new();
    for (index, user, cost) in messages {
        if user {
            turns.push((index, 0));
        }
        if let Some((_, total)) = turns.last_mut() {
            *total = total.saturating_add(cost);
        }
    }
    let (_, current) = turns.pop()?;
    let (mut start, previous) = turns.pop()?;
    let mut remaining = (input_budget / 3)
        .min(20_000)
        .saturating_sub(current)
        .saturating_sub(previous);
    for (index, cost) in turns.into_iter().rev() {
        if cost > remaining {
            break;
        }
        remaining -= cost;
        start = index;
    }
    Some(start)
}

/// 一次装配的降级状态：早期工具结果是否已占位化（幂等保护）。
#[derive(Default)]
struct PruneState {
    done: bool,
    pruned_count: usize,
}

#[derive(Clone, Default)]
struct MessagePolicy {
    optional_background: bool,
    time_reminder: bool,
    time_anchor: Option<String>,
    native_exchange: exchanges::MessageExchange,
    segment: ContextSegment,
    report_id: usize,
}

fn segment_policy(
    message: &super::memory::ContextMessage,
    index: usize,
    latest_user: Option<usize>,
) -> ContextSegment {
    let mut segment = message.segment.clone();
    // Content can change when current-time blocks refresh or text protocols are normalized.
    segment.version = crate::storage::knowledge::content_hash(&message.content);
    if message.time_reminder || message.sampled_time.is_some() {
        segment.purpose = SegmentPurpose::TimeContext;
        segment.origin = SegmentOrigin::Clock;
    } else if Some(index) == latest_user {
        segment.purpose = SegmentPurpose::CurrentInput;
        segment.omission = OmissionPolicy::Required;
    } else if message.role != "system" && latest_user.is_some_and(|latest| index < latest) {
        segment.omission = OmissionPolicy::WholeEarlierTurn;
        if message.role == "user" {
            segment.purpose = SegmentPurpose::History;
        }
    }
    if message.optional_background && message.role == "system" {
        segment.omission = OmissionPolicy::OptionalBackground;
    }
    segment
}

/// Request-only metadata follows message mutations and smaller-window retries.
/// It is never added to the serialized payload.
#[derive(Clone)]
pub(crate) struct RequestPolicies {
    pub(crate) input_cap: Option<usize>,
    messages: Vec<MessagePolicy>,
    history_omitted: bool,
    next_report_id: usize,
    selection_omissions: Vec<SelectionOmission>,
    /// 早期工具结果占位化状态（fit 内幂等，只试一轮防死循环）。
    pub(crate) pruned_tool_results: usize,
    tool_results_pruned: bool,
    deduplicated: Vec<(usize, Value, MessagePolicy)>,
    readonly_tools: std::collections::HashSet<String>,
}

impl RequestPolicies {
    pub(crate) fn input_limit(&self, window: usize, output: usize) -> Result<usize> {
        let total = input_limit(window, output)?;
        Ok(self.input_cap.map_or(total, |limit| limit.min(total)))
    }
    /// Commit the same reversible compaction used by send before a tool sizes
    /// its response. Otherwise the agent measures the untrimmed history while
    /// the provider sends a different, fitted copy, often reporting zero room.
    pub(crate) fn reserve_tool_results(
        &self,
        model: &str,
        request: &Value,
        context: &mut Vec<super::memory::ContextMessage>,
        window: usize,
        output: usize,
        reserve: usize,
    ) -> Result<()> {
        let mut best = (request.clone(), self.clone());
        best.1.fit(model, &mut best.0, window, output)?;
        let wire = best.0["messages"].as_array().expect("fitted messages");
        let retained_start = recent_turn_start(
            wire.iter().enumerate().map(|(index, message)| {
                (
                    index,
                    message["role"] == "user",
                    text_tokens(model, &message.to_string()) + 12,
                )
            }),
            self.input_limit(window, output)?,
        )
        .map(|index| best.1.messages[index].report_id);
        let previous_start = wire
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, message)| message["role"] == "user")
            .nth(1)
            .map(|(index, _)| best.1.messages[index].report_id);
        let minimum_reserve = reserve.min(4096);
        // Search in bounded 128-token increments; never increase the physical
        // window or reduce the actual output reserve to manufacture headroom.
        for (protected_start, target) in
            [(retained_start, reserve), (previous_start, minimum_reserve)]
        {
            if input_tokens(model, &best.0).saturating_add(target)
                <= self.input_limit(window, output)?
            {
                continue;
            }
            let mut low = 1usize;
            let mut high = target / 128;
            while low <= high {
                let mid = low + (high - low) / 2;
                let mut candidate = (request.clone(), self.clone());
                match candidate.1.fit(
                    model,
                    &mut candidate.0,
                    window,
                    output.saturating_add(mid * 128),
                ) {
                    Ok(_)
                        if protected_start.is_none_or(|id| {
                            candidate
                                .1
                                .messages
                                .iter()
                                .any(|policy| policy.report_id == id)
                        }) =>
                    {
                        if input_tokens(model, &candidate.0) < input_tokens(model, &best.0) {
                            best = candidate;
                        }
                        low = mid + 1;
                    }
                    Ok(_) => high = mid - 1,
                    Err(error) if error.downcast_ref::<RequestBudgetError>().is_some() => {
                        high = mid - 1;
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        // Tool reservation rewrites the caller's reusable context. Keep
        // duplicates there: a later fit may omit the rule that replaced them.
        best.1.restore_deduplicated(&mut best.0);
        let wire = best.0["messages"].as_array().expect("fitted messages");
        let mut fitted = Vec::with_capacity(wire.len());
        for (message, policy) in wire.iter().zip(best.1.messages.iter()) {
            let content = message["content"]
                .as_str()
                .ok_or_else(|| RequestBudgetError("工具预算仅支持文本上下文".into()))?;
            let mut restored = context.get(policy.report_id).cloned().unwrap_or_else(|| {
                super::memory::ContextMessage::new(
                    message["role"].as_str().unwrap_or("system"),
                    content,
                )
            });
            restored.content = content.to_owned();
            restored.segment = policy.segment.clone();
            restored.time_reminder = policy.time_reminder;
            fitted.push(restored);
        }
        validate_context_exchanges(&fitted)?;
        *context = fitted;
        Ok(())
    }

    pub(crate) fn set_readonly_tools<'a>(
        &mut self,
        tools: impl IntoIterator<Item = &'a super::tool::ToolSpec>,
    ) {
        self.readonly_tools = tools
            .into_iter()
            .filter(|tool| tool.is_readonly)
            .map(|tool| tool.name.clone())
            .collect();
    }

    pub(crate) fn from_context(messages: &[super::memory::ContextMessage]) -> Self {
        let covered = super::time_context::current_anchor_index(messages);
        let latest_user = messages.iter().rposition(|m| m.role == "user");
        Self {
            input_cap: None,
            pruned_tool_results: 0,
            tool_results_pruned: false,
            deduplicated: Vec::new(),
            readonly_tools: std::collections::HashSet::new(),
            messages: messages
                .iter()
                .enumerate()
                .map(|(index, m)| MessagePolicy {
                    optional_background: m.optional_background && m.role == "system",
                    time_reminder: m.time_reminder,
                    native_exchange: exchanges::MessageExchange::from_context(m),
                    report_id: index,
                    segment: segment_policy(m, index, latest_user),
                    time_anchor: (Some(index) != covered)
                        .then(|| {
                            super::time_context::reminder_for(m, &super::time_context::SystemClock)
                        })
                        .flatten()
                        .map(|hint| hint.content),
                })
                .collect(),
            history_omitted: false,
            next_report_id: messages.len(),
            selection_omissions: messages
                .iter()
                .flat_map(|m| m.selection_omissions.clone())
                .collect(),
        }
    }

    fn plain(request: &Value) -> Self {
        let latest_user = request["messages"]
            .as_array()
            .and_then(|messages| messages.iter().rposition(|m| m["role"] == "user"));
        Self {
            input_cap: None,
            pruned_tool_results: 0,
            tool_results_pruned: false,
            deduplicated: Vec::new(),
            readonly_tools: std::collections::HashSet::new(),
            messages: request["messages"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(index, message)| MessagePolicy {
                    native_exchange: exchanges::MessageExchange::from_value(message),
                    report_id: index,
                    segment: segment_policy(
                        &super::memory::ContextMessage::new(
                            message["role"].as_str().unwrap_or(""),
                            message["content"].as_str().unwrap_or(""),
                        ),
                        index,
                        latest_user,
                    ),
                    ..Default::default()
                })
                .collect(),
            history_omitted: false,
            next_report_id: request["messages"].as_array().map_or(0, Vec::len),
            selection_omissions: Vec::new(),
        }
    }

    fn insert(
        &mut self,
        messages: &mut Vec<Value>,
        index: usize,
        message: Value,
        mut policy: MessagePolicy,
    ) {
        policy.report_id = self.next_report_id;
        self.next_report_id += 1;
        policy.segment = ContextSegment::new(
            if policy.time_reminder {
                SegmentPurpose::TimeContext
            } else {
                SegmentPurpose::BudgetNotice
            },
            if policy.time_reminder {
                SegmentOrigin::Clock
            } else {
                SegmentOrigin::Application
            },
            None,
            message["content"].as_str().unwrap_or(""),
            OmissionPolicy::Required,
        );
        messages.insert(index, message);
        self.messages.insert(index, policy);
    }

    /// 找到还能被截断的最大补充材料（TaskSupplement）的下标。
    /// 只碰纯文本（Plain）消息：多模态数组与工具消息不动。
    fn largest_trimable_supplement(&self, messages: &[Value]) -> Option<usize> {
        let mut best: Option<(usize, usize)> = None;
        for (i, policy) in self.messages.iter().enumerate() {
            if policy.segment.purpose != SegmentPurpose::TaskSupplement
                || policy.native_exchange != exchanges::MessageExchange::Plain
            {
                continue;
            }
            let trimable = messages
                .get(i)
                .and_then(|m| m["content"].as_str())
                .and_then(supplement_halved)
                .map(|halved| halved.chars().count())
                .unwrap_or(0);
            if trimable > 0 && best.is_none_or(|(_, n)| trimable > n) {
                best = Some((i, trimable));
            }
        }
        best.map(|(i, _)| i)
    }

    fn restore_deduplicated(&mut self, request: &mut Value) {
        if let Some(messages) = request["messages"].as_array_mut() {
            for (index, message, policy) in self.deduplicated.drain(..).rev() {
                let index = index.min(messages.len());
                messages.insert(index, message);
                self.messages.insert(index, policy);
            }
        }
    }

    /// Only full rule bodies still present in the fitted wire request can
    /// replace a memory. Never use essence tags, substrings or previous turns.
    fn deduplicate_rule_memories(&mut self, request: &mut Value) {
        let Some(messages) = request["messages"].as_array_mut() else {
            return;
        };
        let mut rule_hashes = std::collections::HashSet::new();
        for (message, policy) in messages.iter().zip(&self.messages) {
            if policy.segment.origin != SegmentOrigin::Rules
                || policy.segment.purpose != SegmentPurpose::ToolResult
            {
                continue;
            }
            let text = message["content"].as_str().unwrap_or("");
            if let Some(start) = text.find('{') {
                if let Ok(value) = serde_json::from_str::<Value>(&text[start..]) {
                    for rule in value["active_rules"].as_array().into_iter().flatten() {
                        if let Some(hash) = super::memory::claims::complete_rule_memory_hash(rule) {
                            rule_hashes.insert(hash);
                        }
                    }
                }
            }
        }
        for index in (0..self.messages.len()).rev() {
            if self.messages[index].segment.purpose != SegmentPurpose::PersonalMemory {
                continue;
            }
            let text = messages[index]["content"].as_str().unwrap_or("");
            let body_hash = text
                .find('{')
                .and_then(|start| serde_json::from_str::<Value>(&text[start..]).ok())
                .and_then(|value| value["body_hash"].as_str().map(String::from));
            if body_hash.is_some_and(|hash| rule_hashes.contains(&hash)) {
                let message = messages.remove(index);
                let policy = self.messages.remove(index);
                self.deduplicated.push((index, message, policy));
            }
        }
    }

    pub(crate) fn fit(
        &mut self,
        model: &str,
        request: &mut Value,
        window: usize,
        output: usize,
    ) -> Result<usize> {
        self.restore_deduplicated(request);
        let limit = self.input_limit(window, output)?;
        if request["messages"].as_array().map(Vec::len) != Some(self.messages.len()) {
            return Err(RequestBudgetError("请求上下文元信息与消息数量不一致".into()).into());
        }
        // Reject malformed history before optional removal or turn trimming can
        // hide it. Identity metadata survives provider-specific serialization.
        exchanges::validate(self.messages.iter().map(|m| &m.native_exchange))?;
        if input_tokens(model, request) > limit
            && self.messages.iter().any(|m| m.optional_background)
        {
            let messages = request["messages"]
                .as_array_mut()
                .expect("request messages");
            for i in (0..self.messages.len()).rev() {
                if self.messages[i].optional_background {
                    messages.remove(i);
                    self.messages.remove(i);
                }
            }
            self.insert(messages, 1.min(messages.len()), serde_json::json!({"role":"system", "content":"可选的跨对话背景因请求预算已省略；不要假装记得未提供的背景。"}), MessagePolicy::default());
        }
        loop {
            // History removal may expose a user that previously needed no
            // reminder. Give the first retained user its own true timestamp.
            // （块作用域：量长度之前释放 request 的可变借用）
            {
                let messages = request["messages"]
                    .as_array_mut()
                    .expect("request messages");
                if let Some(first) = messages.iter().position(|m| m["role"] == "user") {
                    if !self
                        .messages
                        .get(first + 1)
                        .is_some_and(|m| m.time_reminder)
                    {
                        if let Some(anchor) = self.messages[first].time_anchor.clone() {
                            self.insert(
                                messages,
                                first + 1,
                                serde_json::json!({"role":"system", "content":anchor}),
                                MessagePolicy {
                                    time_reminder: true,
                                    ..Default::default()
                                },
                            );
                        }
                    }
                }
            } // 释放 request 可变借用
            let count = input_tokens(model, request);
            if count <= limit {
                self.deduplicate_rule_memories(request);
                exchanges::validate(self.messages.iter().map(|m| &m.native_exchange))?;
                return Ok(input_tokens(model, request));
            }
            // 砍轮之前先瘦身可再生内容：早期工具结果换占位（保留最近 3 次）。
            // 工具结果重新调用即可取回，比丢对话历史便宜；消息本身留在位上，
            // tool_call_id 配对不动，exchange 校验不受影响。占位后若无净收益
            // （工具结果本来就小），标记完成并落到砍轮路径，防死循环。
            if !self.tool_results_pruned {
                self.tool_results_pruned = true;
                let before = count;
                let pruned = {
                    let messages = request["messages"]
                        .as_array_mut()
                        .expect("request messages");
                    prune_old_tool_results(messages, 3, &self.readonly_tools)
                };
                self.pruned_tool_results = pruned;
                if pruned > 0 && input_tokens(model, request) < before {
                    continue;
                }
            }
            // 碍轮之前先截断补充材料（2026-10-18 事故「预算前移」）：补充材料
            // 是唯一可以无损重取的必要段（原文保存在输入队列记录），手机端曾
            // 一次挂 27 页全文导致整轮被拒、用户看不到任何回答。截断挂载并
            // 如实声明优于拒绝整轮；每次砰掉最大的超限材料的一半，直到回到
            // 预算内或材料已到保留下限。
            let supplement_index = {
                let messages = request["messages"].as_array().expect("request messages");
                self.largest_trimable_supplement(messages)
            };
            if let Some(index) = supplement_index {
                let messages = request["messages"]
                    .as_array_mut()
                    .expect("request messages");
                let content = messages[index]["content"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                if let Some(halved) = supplement_halved(&content) {
                    messages[index]["content"] = serde_json::Value::String(halved.clone());
                    if let Some(policy) = self.messages.get_mut(index) {
                        policy.segment.version = crate::storage::knowledge::content_hash(&halved);
                    }
                    continue;
                }
            }
            let turns: Vec<_> = request["messages"]
                .as_array()
                .expect("request messages")
                .iter()
                .enumerate()
                .filter(|(_, m)| m["role"] == "user")
                .map(|(i, _)| i)
                .collect();
            // A large tool result can exceed the window even in the first turn.
            // Shrink it before concluding that only the current user input remains
            // and cannot be recovered.
            if turns.len() <= 2 {
                let index = {
                    let messages = request["messages"].as_array().expect("request messages");
                    largest_trimmable_tool_result(messages)
                };
                if let Some(index) = index {
                    let messages = request["messages"]
                        .as_array_mut()
                        .expect("request messages");
                    let content = messages[index]["content"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string();
                    if let Some(halved) = tool_result_halved(&content) {
                        messages[index]["content"] = serde_json::Value::String(halved.clone());
                        if let Some(policy) = self.messages.get_mut(index) {
                            policy.segment.version =
                                crate::storage::knowledge::content_hash(&halved);
                        }
                        continue;
                    }
                }
            }
            if turns.len() < 2 {
                return Err(RequestBudgetError(format!("请求输入约 {count} token，超过当前输入预算 {limit}（窗口 {window}，输出预留 {output}）；当前轮本身已超过可用上下文，无法继续压缩——请缩短本次输入或改用更大上下文窗口的 Provider")).into());
            }
            // Remove whole earlier user/assistant/tool groups. Required system
            // evidence survives; temporal hints follow their owner instead.
            let (start, end) = (turns[0], turns[1]);
            let messages = request["messages"]
                .as_array_mut()
                .expect("request messages");
            let old = messages.drain(start..end).collect::<Vec<_>>();
            let policies = self.messages.drain(start..end).collect::<Vec<_>>();
            let retained: Vec<_> = old
                .into_iter()
                .zip(policies)
                .filter(|(m, p)| m["role"] == "system" && !p.time_reminder)
                .collect();
            let (retained_messages, retained_policies): (Vec<_>, Vec<_>) =
                retained.into_iter().unzip();
            messages.splice(start..start, retained_messages);
            self.messages.splice(start..start, retained_policies);
            if !self.history_omitted {
                self.insert(messages, 1.min(messages.len()), serde_json::json!({"role":"system", "content":"较早对话因请求预算已省略；不得假装记得省略内容。如当前问题依赖缺失事实，请明确说明。"}), MessagePolicy::default());
                self.history_omitted = true;
            }
        }
    }
}

pub fn fit_request_with_background(
    model: &str,
    request: &mut Value,
    window: usize,
    output: usize,
    optional_indices: &mut Vec<usize>,
) -> Result<usize> {
    let mut policies = RequestPolicies::plain(request);
    for &index in optional_indices.iter() {
        let policy = policies
            .messages
            .get_mut(index)
            .ok_or_else(|| RequestBudgetError("可选上下文索引越界".into()))?;
        policy.optional_background = true;
        policy.segment.omission = OmissionPolicy::OptionalBackground;
    }
    let result = policies.fit(model, request, window, output);
    *optional_indices = policies
        .messages
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.optional_background.then_some(i))
        .collect();
    result
}

/// 把除最近 `keep` 个之外的 role=="tool" 消息内容换成占位文本。
/// 返回实际替换的数量；替换只针对 string content（OpenAI wire 格式）。
fn prune_old_tool_results(
    messages: &mut [Value],
    keep: usize,
    readonly_tools: &std::collections::HashSet<String>,
) -> usize {
    let mut tool_indices: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, m)| m["role"].as_str() == Some("tool"))
        .map(|(i, _)| i)
        .collect();
    let latest_user = messages
        .iter()
        .rposition(|message| message["role"].as_str() == Some("user"));
    let mut replaced = 0;
    // A single large historical read is enough to exceed the budget. Dehydrate
    // it regardless of the recent-results count; current-turn results remain
    // intact so the model can finish the operation it just requested.
    for &index in &tool_indices {
        if latest_user.is_some_and(|latest| index < latest)
            && messages[index]["content"]
                .as_str()
                .is_some_and(|content| content.chars().count() > 2000)
            && let Some(replacement) = readonly_tool_receipt(messages, index, readonly_tools)
            && let Some(content) = messages[index].get_mut("content").filter(|c| c.is_string())
        {
            *content = Value::String(replacement);
            replaced += 1;
        }
    }
    if tool_indices.len() <= keep {
        return replaced;
    }
    tool_indices.sort_by_key(|&index| {
        let failed_turn = messages[..index]
            .iter()
            .rev()
            .find(|message| {
                message["role"].as_str() == Some("assistant") && message["tool_calls"].is_null()
            })
            .is_some_and(|message| {
                let content = message["content"].as_str().unwrap_or_default();
                content.contains("这一轮还没有完成")
                    || content.contains("生成失败")
                    || content.contains("本轮到此为止")
            });
        (!failed_turn, index)
    });
    let cut = tool_indices.len() - keep;
    for &i in &tool_indices[..cut] {
        let already_pruned = messages[i]["content"].as_str().is_some_and(|content| {
            content == PRUNED_TOOL_RESULT_PLACEHOLDER || content.starts_with("【只读工具 ")
        });
        if already_pruned {
            continue;
        }
        let replacement = readonly_tool_receipt(messages, i, readonly_tools)
            .unwrap_or_else(|| PRUNED_TOOL_RESULT_PLACEHOLDER.to_string());
        if let Some(content) = messages[i].get_mut("content").filter(|c| c.is_string()) {
            *content = Value::String(replacement);
            replaced += 1;
        }
    }
    replaced
}

/// 补充材料截断声明的固定尾巴（strip 用，勿改动文案）。
const SUPPLEMENT_HALVED_SUFFIX: &str = "……\n【补充材料因超过请求预算被截断；以上只是部分内容，不得当作全文使用。需要完整材料请缩小范围或分批重新提供。】";

/// 超预算时截断挂载：把最大的补充材料砰半后（含截断声明）返回。
/// 已到保留下限（砰半后不足 2000 字符）则返回 None，交给后续路径处理。
fn supplement_halved(content: &str) -> Option<String> {
    let body = content
        .strip_suffix(SUPPLEMENT_HALVED_SUFFIX)
        .unwrap_or(content);
    let total = body.chars().count();
    if total / 2 < 2000 {
        return None;
    }
    let head: String = body.chars().take(total / 2).collect();
    Some(format!("{head}{SUPPLEMENT_HALVED_SUFFIX}"))
}

/// 工具结果截断声明的固定尾巴（strip 用，勿改动文案）。
pub(crate) const TOOL_RESULT_HALVED_SUFFIX: &str = "……\n【工具结果因超过请求预算被截断；以上只是部分内容，不得当作完整结果使用。需要完整内容请重新调用工具或缩小查询范围。】";

/// R2.5 通用恢复（2026-11-05）：只剩最近两轮、砍无可砍仍超预算时，把
/// 最大的近期工具结果带披露地砰半。工具结果可重新调用取回，带自明标记
/// 的降级优于整轮拒绝（「永不拒绝」红线）。未截断且不足 4000 字符的
/// 小结果（可能是写入回执）不动；已截断的大结果可继续收敛到 2000 字符。
fn tool_result_halved(content: &str) -> Option<String> {
    if serde_json::from_str::<Value>(content).is_ok() {
        return None;
    }
    let truncated = content.ends_with(TOOL_RESULT_HALVED_SUFFIX);
    let body = content
        .strip_suffix(TOOL_RESULT_HALVED_SUFFIX)
        .unwrap_or(content);
    let total = body.chars().count();
    // Once a large result has been truncated, finish at the actual 2,000-char
    // floor. Stopping at 2,001–3,999 solely because another halving would
    // overshoot leaves recoverable requests over budget. Untouched small
    // receipts still never enter this path.
    if total <= 2000 || !truncated && total < 4000 {
        return None;
    }
    let head: String = body.chars().take((total / 2).max(2000)).collect();
    Some(format!("{head}{TOOL_RESULT_HALVED_SUFFIX}"))
}

/// 找内容最大、还能继续截断的工具结果消息下标（只认 string content；
/// 多模态数组与已到截断下限的不算）。
fn largest_trimmable_tool_result(messages: &[Value]) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None;
    for (i, message) in messages.iter().enumerate() {
        if message["role"].as_str() != Some("tool") {
            continue;
        }
        let trimable = message["content"]
            .as_str()
            .and_then(tool_result_halved)
            .map(|halved| halved.chars().count())
            .unwrap_or(0);
        if trimable > 0 && best.is_none_or(|(_, n)| trimable > n) {
            best = Some((i, trimable));
        }
    }
    best.map(|(i, _)| i)
}

/// 内容启发式估算的安全系数：所有比率均在样本基准上加 12% 余量，
/// 保证估算不偏低（宁高不低红线）。
const HEURISTIC_SAFETY: f64 = 1.12;
/// ASCII（英文/JSON/代码，工具 schema 主体）：约 3.4 bytes/token。
/// 基准：34,204 字节 Gitea schema → ~11,200 估算（真实 ~9-12K）。
const ASCII_CHARS_PER_TOKEN: f64 = 3.4;
/// CJK 每字符 token 系数的保守默认值：没有实测数据的模型（未知中转、本地模型）
/// 都用它。基准：1000 汉字 → 2240 估算。
const CJK_TOKENS_PER_CHAR: f64 = 2.0;
/// 有本机实测数据的模型族用的汉字系数（用户 2026-11-17 决定下调）。
///
/// 依据（`budget/accuracy.rs`，2026-11-15，本机 420 次非 tiktoken 请求，deepseek /
/// glm / kimi / gemini / gpt-oss）：系数为 2.0 时整份请求的「真实 prompt_tokens
/// ÷ 估算」中位 0.41–0.46、p95 不超过 0.52、最大 0.67，没有一次低估——估算约为
/// 真实的 2.2–2.4 倍，64K 窗口的输入预算实际只装到约 2 万真实 token。
///
/// 请求里没有按字符类别分开记数，「偏高来自汉字这一项」是推断：普通英文和
/// JSON 按 3.4 字符/token 只高 1.1–1.5 倍（标识符串反而被低估，见
/// `heuristic_tokens`），其余偏差只能来自汉字。取 1.2（含安全系数后每字
/// 1.344）后纯中文正文的估算降四成，引用元数据多的工具结果只降约一成。
/// 它不是测出来的精确值，下调后的请求级偏差也还没有重新测量：依据、本地
/// 旁证与没有做的测量见
/// docs/notes/proposed/architecture/2026-11-13-synthesis-context-supply.md §5.6.1。
/// 低估时仍有两道兜底：usage 锚定收紧预算，上游拒绝后缩窗重试。
const CALIBRATED_CJK_TOKENS_PER_CHAR: f64 = 1.2;

/// 模型是否属于有实测数据、可以用较低汉字系数的族。按模型名最后一段的前缀
/// 判断（兼容 `vendor/model` 写法）。`deepseek-r1` 不算：这个名字多是本地跑的
/// 蒸馏模型，分词器不是 DeepSeek 的。
fn calibrated_family(model: &str) -> bool {
    let lowered = model.to_ascii_lowercase();
    let name = lowered.rsplit('/').next().unwrap_or(&lowered);
    !name.starts_with("deepseek-r1")
        && ["deepseek", "glm", "kimi", "moonshot", "gemini", "gpt-oss"]
            .iter()
            .any(|family| name.starts_with(family))
}

/// 本模型用哪种分词器精确计数；None 表示走内容启发式。
fn tiktoken_family(model: &str) -> Option<&'static tiktoken_rs::CoreBPE> {
    if model.starts_with("gpt-4o")
        || model.starts_with("gpt-5")
        || model.starts_with("o1")
        || model.starts_with("o3")
        || model.starts_with("o4")
    {
        Some(tiktoken_rs::o200k_base_singleton())
    } else if model.starts_with("gpt-4") {
        Some(tiktoken_rs::cl100k_base_singleton())
    } else {
        None
    }
}

pub fn text_tokens(model: &str, text: &str) -> usize {
    match tiktoken_family(model) {
        Some(bpe) => bpe.encode_ordinary(text).len(),
        None if calibrated_family(model) => {
            heuristic_tokens(text, CALIBRATED_CJK_TOKENS_PER_CHAR, true)
        }
        None => heuristic_tokens(text, CJK_TOKENS_PER_CHAR, false),
    }
}

/// 与模型无关的保守估算（汉字按默认系数）。给不随渠道变化的固定配额用，
/// 例如 MCP 工具目录的篇幅上限：同一份目录会发给任何渠道。
pub fn conservative_text_tokens(text: &str) -> usize {
    heuristic_tokens(text, CJK_TOKENS_PER_CHAR, false)
}

/// 预算报告里的估算口径标签。实测工具（`budget/accuracy.rs`）按它分组，所以
/// 估算方法一变标签就得变：下调了汉字系数的族单独一个标签，其余沿用原标签。
pub(crate) fn counting_label(model: &str) -> &'static str {
    if tiktoken_family(model).is_none() && calibrated_family(model) {
        "tiered_estimate(content_heuristic_cjk1.2_idruns_x1.12); segment_counts_are_not_additive"
    } else {
        "tiered_estimate(tiktoken|content_heuristic_x1.12); segment_counts_are_not_additive"
    }
}

/// 非 tiktoken 族的分层估算（L1/L2 合一：族识别已无增量信息，
/// 内容启发式按字符类别分别计费）：
/// - CJK 按字符 × `cjk_tokens_per_char`（默认 2.0，有实测数据的族 1.2）；
/// - ASCII 按字符 ÷ 3.4（JSON/代码/英文经验 BPE 比率）；
/// - `id_runs` 为真时，含数字的连续 ASCII 字母数字串（哈希、UUID、时间戳、
///   编号）按每字符 1 token 计。BPE 对这类串几乎逐字符切分：64 位哈希真实
///   43 token、UUID 34 token，按 ÷3.4 只估出 22 和 12。汉字系数是 2.0 时这个
///   低估被汉字的高估盖住；下调汉字系数的族必须同时把它补上，否则带引用
///   元数据的工具结果（每条引用一个哈希加几个 UUID）会贴着真实值甚至低于它。
/// - 其余字符（带附加符号拉丁文、emoji 等低频）按 1 字/1 token 保守计；
/// - 全部乘 `HEURISTIC_SAFETY`。单次 O(n) 扫描。
fn heuristic_tokens(text: &str, cjk_tokens_per_char: f64, id_runs: bool) -> usize {
    let mut ascii = 0usize;
    let mut dense = 0usize;
    let mut cjk = 0usize;
    let mut other = 0usize;
    // 当前这段连续 ASCII 字母数字串的长度，以及其中是否出现过数字。
    let mut run = 0usize;
    let mut run_has_digit = false;
    let mut close_run = |run: &mut usize, has_digit: &mut bool, ascii: &mut usize| {
        if id_runs && *has_digit {
            dense += *run;
        } else {
            *ascii += *run;
        }
        *run = 0;
        *has_digit = false;
    };
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            run += 1;
            run_has_digit |= ch.is_ascii_digit();
            continue;
        }
        close_run(&mut run, &mut run_has_digit, &mut ascii);
        if is_cjk(ch) {
            cjk += 1;
        } else if ch.is_ascii() {
            ascii += 1;
        } else {
            other += 1;
        }
    }
    close_run(&mut run, &mut run_has_digit, &mut ascii);
    let estimate = ascii as f64 / ASCII_CHARS_PER_TOKEN
        + dense as f64
        + cjk as f64 * cjk_tokens_per_char
        + other as f64;
    (estimate * HEURISTIC_SAFETY).ceil() as usize
}

fn is_cjk(ch: char) -> bool {
    matches!(ch as u32,
        0x4E00..=0x9FFF   // CIR 汉字
        | 0x3400..=0x4DBF // 扩展 A
        | 0x3000..=0x303F // CJK 标点
        | 0x3040..=0x30FF // 日文假名
        | 0xAC00..=0xD7AF // 谚文
        | 0xF900..=0xFAFF // 兼容汉字
    )
}

pub fn default_output(model: &str) -> usize {
    let m = model.to_ascii_lowercase();
    let m = m.rsplit('/').next().unwrap_or(&m); // 兼容 openrouter 风格 vendor/model
    if m.starts_with("deepseek") {
        if m.contains("v3.2")
            || m.contains("v4")
            || m.starts_with("deepseek-reasoner")
            || m.starts_with("deepseek-r1")
        {
            32768
        } else {
            8192
        }
    } else if m.starts_with("gpt-4o")
        || m.starts_with("gpt-5")
        || m.starts_with("o1")
        || m.starts_with("o3")
        || m.starts_with("o4")
        || m.starts_with("glm")
        || m.starts_with("qwen")
        || m.starts_with("kimi")
        || m.starts_with("moonshot")
        || m.starts_with("doubao")
        || m.starts_with("claude")
        || m.starts_with("gemini")
    {
        32768
    } else {
        16384
    }
}

/// 聊天/摘要等对话型任务的输出预留（低于 `default_output` 的生成档）。
///
/// 实测生产聊天多轮 completion 从未超过 2.5K（run 564fe4bb 全轮 ≤2.4K）；
/// 预留 32K 会把 64K 窗口的输入预算砍半，多轮工具结果直接撞本地拒绝
/// （run 8fd94ade，41189 > 29492）。对话路径按 16K 档：既给工具密集轮与
/// 文本协议余量，又把输入预算还给上下文。max_tokens 本身宁大勿小，但
/// 「预留」同时压缩输入预算，必须按任务分开——这是两个不同的量。
/// 结构化生成任务（全页修订/材料处理/摘要冷启动）仍用 `default_output`。
pub fn chat_output(model: &str) -> usize {
    match default_output(model) {
        // 老代硬上限 8K，保留
        8192 => 8192,
        // 其余（32K/16K 生成档）聊天取半，不低于老代档
        n => n.max(16384) / 2,
    }
}

/// Coordinate chat output with the effective working window, not the model's
/// advertised maximum. Reserve at least three quarters for input and framing.
pub(crate) fn chat_output_for_window(model: &str, window: usize) -> usize {
    chat_output(model).min((window / 4).max(1))
}
pub fn input_tokens(model: &str, request: &Value) -> usize {
    // Includes message roles, call IDs/arguments, reasoning, tool schemas and
    // wrapper keys. The extra per-message allowance covers server chat framing.
    text_tokens(model, &request.to_string())
        + request["messages"].as_array().map_or(0, |m| m.len() * 12)
}

pub fn fit_request(
    model: &str,
    request: &mut Value,
    window: usize,
    output: usize,
) -> Result<usize> {
    RequestPolicies::plain(request).fit(model, request, window, output)
}
