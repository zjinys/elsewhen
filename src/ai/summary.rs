//! Budget-triggered, non-destructive conversation summaries. Fixed source
//! chunks and four-way merge nodes are cached separately so interrupted work
//! can resume without claiming that an incomplete prefix has been summarized.
use super::{
    memory::{ContextMessage, OmissionPolicy, SegmentOrigin, SegmentPurpose},
    provider::{AiProvider, AiReply},
};
use crate::storage::{
    MessageSummary, Store,
    chat_summaries::{
        HistorySource, HistorySpan, ProtectedSummary, SummaryBody, SummaryNode, message_basis,
        protected_basis, validate_history_path,
    },
    knowledge::content_hash,
};
use anyhow::{Context, Result, ensure};
use rusqlite::OptionalExtension;
use serde_json::json;
use std::{collections::HashSet, time::Instant};

const STRATEGY: &str = "chat-summary-v2-40cd9207574f1da8";
const CHUNK_CHARS: usize = 2048;
// P1（2026-10-19 摘要事故诊断）：340 条消息冷启动需约 163 个节点，
// 16 请求/轮意味着 11 个生成轮且用户侧全程零可见收益（预案一诊断）。
// 64 让冷启动约 3 轮建出根节点，随后回落稳态——auto mark 滚动后每轮
// 只需个位数调用。后台预热（background_summary_preheat）复用同上限。
const MAX_REQUESTS: usize = 64;
const MAX_SPANS: usize = 8192;
const NODE_TOKEN_LIMIT: usize = 1800;
const GROUP_TOKEN_LIMIT: usize = 12000;

mod attempt;
pub(crate) mod coordinator;
mod metrics;
pub(crate) mod tool_prefix;

#[derive(Clone)]
struct LeafPart {
    span: HistorySpan,
    role: String,
    created_at: String,
    text: String,
}

impl LeafPart {
    fn data(&self) -> serde_json::Value {
        if let Some(reason) = &self.span.gap {
            return json!({"message_id":self.span.message_id,"start_char":self.span.start_char,"end_char":self.span.end_char,"gap":reason,"instruction":"This range is unavailable evidence, not summarized content. Do not infer its facts."});
        }
        json!({"message_id":self.span.message_id,"role":self.role,"created_at":self.created_at,
            "evidence_status":if self.role == "assistant" { "generated_statement_not_independent_evidence; missing_historical_dependencies_are_unknown_not_verified" } else { "original_record_not_automatic_endorsement" },
            "start_char":self.span.start_char,"end_char":self.span.end_char,"original_text":self.text})
    }
}

fn split_history(messages: &[MessageSummary]) -> Result<Vec<LeafPart>> {
    let mut parts = Vec::new();
    for message in messages {
        let chars: Vec<char> = message.content.chars().collect();
        let basis = message_basis(message);
        // Even an empty original has an explicit covered identity.
        let chunks = chars.chunks(CHUNK_CHARS).count().max(1);
        for index in 0..chunks {
            ensure!(parts.len() < MAX_SPANS, "历史摘要范围超出本轮有界选材上限");
            let start = index * CHUNK_CHARS;
            let end = (start + CHUNK_CHARS).min(chars.len());
            parts.push(LeafPart {
                span: HistorySpan {
                    source: HistorySource::Message,
                    message_id: message.id.clone(),
                    start_char: start,
                    end_char: end,
                    message_basis: basis.clone(),
                    gap: None,
                },
                role: message.role.clone(),
                created_at: message.created_at.clone(),
                text: chars[start..end].iter().collect(),
            });
        }
    }
    Ok(parts)
}

fn parse_body(reply: &AiReply, model: &str) -> Result<SummaryBody> {
    ensure!(reply.tool_calls.is_empty(), "摘要请求不能调用工具");
    ensure!(
        !matches!(
            reply.finish_reason.as_deref(),
            Some("length" | "tool_calls" | "function_call")
        ),
        "摘要响应未完整结束"
    );
    ensure!(reply.content.len() <= 65536, "摘要响应过大");
    let text = crate::knowledge::structured_text(reply, "摘要")?;
    // Some compatible providers wrap a complete JSON object in a Markdown
    // fence. Accept only a single whole-response fence, never extract a JSON
    // fragment from prose or a truncated answer.
    let text = crate::knowledge::json_document(text);
    let body: SummaryBody = serde_json::from_str(text).with_context(|| {
        format!(
            "摘要响应不是完整结构化 JSON（字符数={}，首字符={}，finish_reason={:?}）",
            text.chars().count(),
            text.chars()
                .next()
                .map(|c| format!("U+{:04X}", c as u32))
                .unwrap_or_else(|| "无".into()),
            reply.finish_reason
        )
    })?;
    body.validate()?;
    ensure!(
        super::budget::text_tokens(model, &serde_json::to_string(&body)?) <= NODE_TOKEN_LIMIT,
        "摘要响应超过节点预算"
    );
    Ok(body)
}

struct Builder<'a> {
    store: &'a Store,
    conversation: &'a str,
    provider: &'a dyn AiProvider,
    provider_name: &'a str,
    provider_basis: &'a str,
    model: &'a str,
    requests: usize,
    /// 整次摘要的时间预算（issue 2026-10-31 手机实测：507 条会话冷启动摘要
    /// 要几十个请求，手机网络下每个数十秒，生成路径上现场摘要拖过 8 分钟，
    /// 用户只看到「没有回复」。预算超时放弃本轮摘要（回复照常，带降级标注），
    /// 让后台预热慢慢把节点补齐，下次生成就能命中缓存。
    started: std::time::Instant,
    cache_hits: usize,
}

impl Builder<'_> {
    fn request_messages(
        &self,
        input: &serde_json::Value,
        compact: bool,
    ) -> Result<Vec<ContextMessage>> {
        let max_chars = if compact {
            200
        } else if super::budget::text_tokens(self.model, &"测".repeat(100)) > 200 {
            350
        } else {
            900
        };
        Ok(vec![
            ContextMessage::new(
                "system",
                format!(
                    "{}\n{}\n{}\n{}",
                    self.store.prompt_for_run("summary.policy")?,
                    self.store.prompt_for_run("summary.fixed_contract")?,
                    self.store.render_processing_instruction(
                        "summary_limit",
                        &[("max", max_chars.to_string())]
                    )?,
                    self.store.output_language_directive(false)?
                ),
            ),
            ContextMessage::new("user", serde_json::to_string(input)?),
        ])
    }

    fn strategy(&self) -> Result<String> {
        Ok(format!(
            "{STRATEGY}:{}",
            self.store.prompt_dependency(&[
                "summary.policy",
                "summary.fixed_contract",
                "task.processing.fixed_contract"
            ])?
        ))
    }

    fn node(
        &mut self,
        spans: Vec<HistorySpan>,
        children: Vec<String>,
        input: serde_json::Value,
        compact: bool,
        protected: Vec<ProtectedSummary>,
    ) -> Result<SummaryNode> {
        super::generation::check(self.store)?;
        // 时间预算止损（issue 2026-10-31）：生成路径上现场摘要若被慢网络
        // 拖住，主回复会跟着无限等待。超预算即放弃本轮摘要，回复照常
        // 生成并带降级标注；后台预热会继续补节点，下次命中缓存。
        const SUMMARY_TIME_BUDGET: std::time::Duration = std::time::Duration::from_secs(45);
        let evidence = spans
            .iter()
            .filter(|span| span.gap.is_none())
            .map(|span| {
                self.store.context_evidence(
                    match span.source {
                        HistorySource::Message => "message",
                        HistorySource::ToolExchange => "exchange",
                    },
                    &span.message_id,
                )
            })
            .collect::<Result<Vec<_>>>()?;
        let basis_hash =
            content_hash(&json!({"spans":spans,"evidence":evidence,"children":children,"compact":compact,"protected":protected,"prompt_dependency":self.store.prompt_dependency(&["summary.policy","summary.fixed_contract","task.processing.fixed_contract"])?}).to_string());
        let strategy = self.strategy()?;
        if let Some(node) = self.store.summary_node(
            self.conversation,
            &basis_hash,
            &strategy,
            self.provider_basis,
        )? {
            self.cache_hits += 1;
            crate::logging::log_always(&format!(
                "[summary] node={} source={} cache=hit spans={}",
                node.id,
                if self.store.chat_run_identity.is_some() {
                    "chat_run"
                } else {
                    "background_or_preview"
                },
                node.spans.len()
            ));
            return Ok(node);
        }
        let all_gaps = spans.iter().all(|span| {
            span.gap.is_some() || protected.iter().any(|item| item.spans.contains(span))
        });
        ensure!(
            all_gaps || self.started.elapsed() <= SUMMARY_TIME_BUDGET,
            "摘要时间预算已到（{:?}，{} 请求），放弃本轮等待后台预热",
            self.started.elapsed(),
            self.requests
        );
        ensure!(
            all_gaps || self.requests < MAX_REQUESTS,
            "本轮摘要请求上限已到，完整覆盖尚未就绪"
        );
        let messages = self.request_messages(&input, compact)?;
        ensure!(
            all_gaps || self.provider.fits_request(&messages)?,
            "摘要请求超出子模型容量"
        );
        let started = Instant::now();
        let node_id = content_hash(&json!([self.conversation, basis_hash, strategy]).to_string());
        let mut attempt = if all_gaps {
            None
        } else {
            Some(attempt::Attempt::acquire(
                self.store,
                self.conversation,
                &node_id,
                self.provider_basis,
            )?)
        };
        let reply = if all_gaps {
            AiReply::text(json!({"goals":[],"constraints":[],"facts":[],"decisions":[],"unfinished":["无额外自动结论。人工条目单独保留；标记为缺口的范围没有有效总结，需要时重新取得合格来源。"]}).to_string())
        } else {
            self.requests += 1;
            super::generation::auxiliary_request(
                self.store,
                &attempt
                    .as_ref()
                    .context("摘要占用缺失")?
                    .provider(self.provider),
                self.provider_name,
                messages,
            )
            .inspect_err(|error| {
                crate::logging::log_always(&format!(
                    "[summary] node={node_id} 请求 #{} 失败（{:?}）：{error:#}",
                    self.requests,
                    started.elapsed()
                ));
            })?
        };
        crate::logging::log_always(&format!(
            "[summary] 请求 #{} 完成，耗时 {:?}",
            self.requests,
            started.elapsed()
        ));
        let body = parse_body(&reply, self.model)
            .map_err(|error| anyhow::anyhow!("{error} (node={node_id})"))?;
        // 节点 id 只锚定「会话 + 内容基 + 策略」，不掺渠道：不同渠道对同
        // 一逻辑节点建出的正文落同一行（INSERT OR IGNORE 去重），换渠道
        // 不再冷启动重建整套树。渠道细节保留在 provider_basis/model 溶源。
        let node = SummaryNode {
            id: node_id,
            conversation_id: self.conversation.into(),
            basis_hash,
            spans,
            children,
            protected,
            strategy,
            provider_basis: self.provider_basis.into(),
            model: reply.model.clone(),
            body,
            prompt_tokens: reply.usage.as_ref().map(|usage| usage.prompt_tokens),
            completion_tokens: reply.usage.as_ref().map(|usage| usage.completion_tokens),
            elapsed_ms: started.elapsed().as_millis().min(i64::MAX as u128) as u64,
        };
        let transaction = self.store.begin_write_transaction()?;
        if let Some(attempt) = &attempt {
            attempt.current()?;
        }
        self.store.commit_summary_node(&node)?;
        if let Some(attempt) = &mut attempt {
            attempt.finish()?;
        }
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(node)
    }

    fn build(&mut self, messages: &[MessageSummary]) -> Result<SummaryNode> {
        self.build_parts(split_history(messages)?)
    }

    fn build_parts(&mut self, parts: Vec<LeafPart>) -> Result<SummaryNode> {
        let mut nodes = Vec::new();
        let mut group: Vec<LeafPart> = Vec::new();
        let mut group_tokens = 0;
        let mut pending: std::collections::VecDeque<_> = parts.into();
        while let Some(mut part) = pending.pop_front() {
            let kind = match part.span.source {
                HistorySource::Message => "message",
                HistorySource::ToolExchange => "exchange",
            };
            if self
                .store
                .validate_context_evidence(
                    &self.store.context_evidence(kind, &part.span.message_id)?,
                )
                .is_err()
            {
                part.span.gap = Some("evidence_unavailable".into());
                part.text.clear();
            }
            let cost = super::budget::text_tokens(self.model, &part.data().to_string());
            let mut data: Vec<_> = group.iter().map(LeafPart::data).collect();
            data.push(part.data());
            let fits = part.span.gap.is_some()
                || self.provider.fits_request(&self.request_messages(
                    &json!({"kind":"original_history_spans","parts":data}),
                    false,
                )?)?;
            if !group.is_empty() && (group_tokens + cost > GROUP_TOKEN_LIMIT || !fits) {
                nodes.push(self.leaf(std::mem::take(&mut group))?);
                group_tokens = 0;
                pending.push_front(part);
                continue;
            }
            if !fits {
                let chars: Vec<_> = part.text.chars().collect();
                ensure!(chars.len() > 1, "摘要最小输入无法容纳");
                let split = chars.len() / 2;
                let mut first = part.clone();
                let mut second = part;
                first.text = chars[..split].iter().collect();
                first.span.end_char = first.span.start_char + split;
                second.text = chars[split..].iter().collect();
                second.span.start_char = first.span.end_char;
                pending.push_front(second);
                pending.push_front(first);
                continue;
            }
            group_tokens += cost;
            group.push(part);
        }
        if !group.is_empty() {
            nodes.push(self.leaf(group)?);
        }
        self.merge_nodes(nodes)
    }

    fn merge_nodes(&mut self, mut nodes: Vec<SummaryNode>) -> Result<SummaryNode> {
        ensure!(!nodes.is_empty(), "没有可摘要的历史");
        while nodes.len() > 1 {
            let mut merged = Vec::new();
            let mut position = 0;
            while position < nodes.len() {
                let mut count = (nodes.len() - position).min(4);
                if count == 1 {
                    merged.push(nodes[position].clone());
                    break;
                }
                while count > 2 && !self.merge_fits(&nodes[position..position + count])? {
                    count -= 1;
                }
                let mut group = nodes[position..position + count].to_vec();
                if !self.merge_fits(&group)? {
                    for node in &mut group {
                        *node = self.merge(std::slice::from_ref(node), true)?;
                    }
                    ensure!(self.merge_fits(&group)?, "摘要最小归并请求超出子模型容量");
                }
                merged.push(self.merge(&group, false)?);
                position += count;
            }
            nodes = merged;
        }
        Ok(nodes.remove(0))
    }

    fn leaf(&mut self, group: Vec<LeafPart>) -> Result<SummaryNode> {
        self.node(group.iter().map(|part| part.span.clone()).collect(), Vec::new(),
            json!({"kind":"original_history_spans","parts":group.iter().map(LeafPart::data).collect::<Vec<_>>()}), false, Vec::new())
    }

    fn merge(&mut self, nodes: &[SummaryNode], compact: bool) -> Result<SummaryNode> {
        let strategy = self.strategy()?;
        ensure!(
            nodes.iter().all(|node| node.strategy == strategy),
            "summary_language_strategy_mismatch"
        );
        self.node(
            nodes.iter().flat_map(|node| node.spans.clone()).collect(),
            nodes.iter().map(|node| node.id.clone()).collect(),
            Self::merge_input(nodes),
            compact,
            nodes
                .iter()
                .flat_map(|node| node.protected.clone())
                .collect(),
        )
    }

    fn merge_input(nodes: &[SummaryNode]) -> serde_json::Value {
        json!({"kind":"generated_summaries_not_original_text","parts":nodes.iter().filter(|node| node.spans.iter().any(|span| span.gap.is_none() && !node.protected.iter().any(|item| item.spans.contains(span)))).map(|node| json!({"summary_id":node.id,"body":node.body})).collect::<Vec<_>>()})
    }

    fn merge_fits(&self, nodes: &[SummaryNode]) -> Result<bool> {
        let input = Self::merge_input(nodes);
        if input["parts"].as_array().is_some_and(Vec::is_empty) {
            return Ok(true);
        }
        self.provider
            .fits_request(&self.request_messages(&input, false)?)
    }

    fn protect(&mut self, mark: &crate::storage::PageMark) -> Result<SummaryNode> {
        let original = self
            .store
            .summary_node_by_id(self.conversation, &mark.summary_node_id)?
            .context("人工摘要来源不可用")?;
        let body = serde_json::from_str(
            mark.override_json
                .as_deref()
                .context("人工摘要编辑不存在")?,
        )?;
        let protected = ProtectedSummary {
            mark_id: mark.id.clone(),
            basis: protected_basis(mark),
            spans: original.spans.clone(),
            body,
        };
        self.node(
            original.spans,
            Vec::new(),
            json!({}),
            false,
            vec![protected],
        )
    }

    fn rebuild_prefix(
        &mut self,
        mark: &crate::storage::PageMark,
        history: &[MessageSummary],
    ) -> Result<SummaryNode> {
        let encoded: String = self.store.connection.query_row(
            "SELECT protected_json FROM chat_summary_nodes WHERE id=?1 AND conversation_id=?2",
            rusqlite::params![mark.summary_node_id, self.conversation],
            |row| row.get(0),
        )?;
        let previous: Vec<ProtectedSummary> = serde_json::from_str(&encoded)?;
        let mut blocks = Vec::new();
        for item in previous {
            let revoked: bool = self.store.connection.query_row(
                "SELECT revoked FROM conversation_page_marks WHERE id=?1",
                [&item.mark_id],
                |row| row.get(0),
            )?;
            if revoked {
                continue;
            }
            let Some(current) = self.store.page_mark_by_id(&item.mark_id)? else {
                continue;
            };
            let Some(original) = self
                .store
                .summary_node_by_id(self.conversation, &current.summary_node_id)
                .ok()
                .flatten()
            else {
                continue;
            };
            if current.override_json.is_none() {
                continue;
            }
            let first = original.spans.first().context("人工摘要范围为空")?;
            let last = original.spans.last().context("人工摘要范围为空")?;
            let start = history
                .iter()
                .position(|message| message.id == first.message_id)
                .context("人工摘要不属于待重建前缀")?;
            let end = history
                .iter()
                .position(|message| message.id == last.message_id)
                .context("人工摘要不属于待重建前缀")?
                + 1;
            blocks.push((start, end, current));
        }
        blocks.sort_by_key(|(start, _, _)| *start);
        let mut position = 0;
        let mut nodes = Vec::new();
        for (start, end, current) in blocks {
            ensure!(start >= position, "人工摘要范围重叠");
            if start > position {
                nodes.push(self.build(&history[position..start])?);
            }
            nodes.push(self.protect(&current)?);
            position = end;
        }
        if position < history.len() {
            nodes.push(self.build(&history[position..])?);
        }
        self.merge_nodes(nodes)
    }
}

fn summary_context(store: &Store, node: &SummaryNode) -> Result<ContextMessage> {
    render_summary_context(store, node, "summary_context")
}

fn checkpoint_context(store: &Store, node: &SummaryNode) -> Result<ContextMessage> {
    render_summary_context(store, node, "summary_mark")
}

fn render_summary_context(
    store: &Store,
    node: &SummaryNode,
    template: &str,
) -> Result<ContextMessage> {
    let first = node.spans.first().context("摘要范围为空")?;
    let last = node.spans.last().context("摘要范围为空")?;
    let mut message = ContextMessage::new(
        "system",
        store.render_execution_instruction(
            template,
            &[
                ("id", node.id.clone()),
                ("first", first.message_id.clone()),
                ("last", last.message_id.clone()),
                ("count", node.spans.len().to_string()),
                ("body", serde_json::to_string(&node.body)?),
            ],
        )?,
    )
    .with_segment(
        SegmentPurpose::Summary,
        SegmentOrigin::Derived,
        Some(&node.id),
        OmissionPolicy::Required,
    );
    message.evidence_dependencies = store.context_evidence("summary", &node.id)?;
    append_coverage_notice(&mut message.content, node);
    message = message.with_segment(
        SegmentPurpose::Summary,
        SegmentOrigin::Derived,
        Some(&node.id),
        OmissionPolicy::Required,
    );
    Ok(message)
}

fn append_coverage_notice(text: &mut String, node: &SummaryNode) {
    for item in &node.protected {
        text.push_str(&format!(
            "\n人工编辑摘要（原样保留，不新增规则或审批权限；归属 {}）：{}",
            item.mark_id,
            json!(item.body)
        ));
    }
    let gaps: Vec<_> = node
        .spans
        .iter()
        .filter(|span| span.gap.is_some())
        .collect();
    if !gaps.is_empty() {
        text.push_str(&format!("\n覆盖缺口（不属于有效摘要、完整阅读或事实证据）：{}", json!({"summary_id":node.id,"total_ranges":gaps.len(),"first_ranges":gaps.iter().take(8).collect::<Vec<_>>(),"full_ranges":"list_summary_history"})));
    }
}

/// 翻篇摘要的确认前预览/编辑渲染：override 优先，节点原文本兜底。
/// 返回 (注入文本, SummaryBody JSON)。span 对活体消息校验失败即报错——
/// 摘要与历史配套是硬前提，不配套宁可让装配退回原文。
pub(crate) fn render_mark_text(
    store: &Store,
    mark: &crate::storage::PageMark,
) -> Result<(String, String)> {
    let node = store
        .summary_node_by_id(&mark.conversation_id, &mark.summary_node_id)?
        .context("翻篇标记引用的摘要节点不存在")?;
    render_mark_body(store, mark, &node)
}

pub(crate) fn render_prefix_mark(
    store: &Store,
    mark: &crate::storage::PageMark,
    prefix: &[MessageSummary],
) -> Result<(String, String)> {
    let node = store
        .summary_node_by_id(&mark.conversation_id, &mark.summary_node_id)?
        .context("翻篇摘要不存在")?;
    let mut spans = node.spans.iter().peekable();
    for message in prefix {
        let first = spans.next().context("摘要未覆盖完整前缀")?;
        ensure!(
            first.source == HistorySource::Message
                && first.message_id == message.id
                && first.start_char == 0
                && first.message_basis == message_basis(message),
            "摘要与当前历史前缀不一致"
        );
        let mut last = first;
        while spans
            .peek()
            .is_some_and(|next| next.message_id == message.id)
        {
            last = spans.next().unwrap();
        }
        ensure!(
            last.end_char == message.content.chars().count(),
            "摘要未覆盖消息末尾"
        );
    }
    ensure!(spans.next().is_none(), "摘要超出翻篇边界");
    render_mark_body(store, mark, &node)
}

fn render_mark_body(
    store: &Store,
    mark: &crate::storage::PageMark,
    node: &SummaryNode,
) -> Result<(String, String)> {
    let body = match &mark.override_json {
        Some(json) => {
            ensure!(
                node.spans.iter().all(|span| span.gap.is_none()),
                "人工编辑不能将覆盖缺口提升为有效事实"
            );
            let body: SummaryBody =
                serde_json::from_str(json).context("标记覆盖不是合法摘要 JSON")?;
            body.validate().context("标记覆盖未通过摘要校验")?;
            body
        }
        None => node.body.clone(),
    };
    let body_json = serde_json::to_string(&body).context("摘要序列化失败")?;
    let mut edited = node.clone();
    edited.body = body;
    Ok((checkpoint_context(store, &edited)?.content, body_json))
}

/// 手动/自动翻篇：走 chat-summary-v1 同一条生成与缓存管道产出边界摘要
/// 摘要节点，再落 PageMark。boundary 及更早的消息被标记覆盖。
#[allow(clippy::too_many_arguments)]
pub(crate) fn generate_page_mark(
    store: &Store,
    conversation: &str,
    boundary_message_id: &str,
    provider: &dyn AiProvider,
    provider_name: &str,
    provider_basis: &str,
    model: &str,
    kind: &str,
) -> Result<String> {
    let _scope = super::generation::ExecutionScope::enter(store);
    let history = store.list_messages(conversation)?;
    let dependency = store.prompt_dependency(&[
        "summary.policy",
        "summary.fixed_contract",
        "task.processing.fixed_contract",
    ])?;
    let _prompt_scope = store.prompt_scope(
        "background_task",
        &format!(
            "summary:{conversation}:{provider_basis}:{STRATEGY}:{}:{dependency}",
            history.last().map(|m| m.id.as_str()).unwrap_or("empty")
        ),
    )?;
    validate_history_path(&history)?;
    let Some(position) = history.iter().position(|m| m.id == boundary_message_id) else {
        anyhow::bail!("边界消息不在当前会话中");
    };
    let selected = &history[..=position];
    ensure!(
        selected.iter().any(|m| m.role == "user"),
        "翻篇边界前没有用户消息，无可摘要内容"
    );
    let mut builder = Builder {
        store,
        conversation,
        provider,
        provider_name,
        provider_basis,
        model,
        started: std::time::Instant::now(),
        requests: 0,
        cache_hits: 0,
    };
    let node = builder.build(selected)?;
    // 节点覆盖必须与消息链配套（边界前全覆盖、无重叠空洞）。
    store.validate_history_spans(conversation, &node.spans)?;
    let mark_id = store.create_page_mark(conversation, boundary_message_id, &node.id, kind)?;
    super::generation::event(
        store,
        "page_marked",
        json!({"mark_id":mark_id,"boundary":boundary_message_id,"kind":kind,"summary_id":node.id,"requests":builder.requests,"cache_hits":builder.cache_hits,"covered_messages":selected.len()}),
    )?;
    Ok(mark_id)
}

/// Receives uncompressed original history plus dynamic required context. The
/// caller still runs C05 selection and the complete provider payload gate.
/// 一次 apply 的计量快照：请求/命中数与成败。背景预热用它决定「这棵
/// 树还要不要继续推下一批」（P1 修复 c）；生成链路调用方直接丢弃。
#[derive(Debug, Clone, Copy)]
pub(crate) struct SummaryProgress {
    pub requests: usize,
    pub cache_hits: usize,
    /// build 失败（撞顶或结构错误）；失败细节已由 P0-a 事件留痕。
    pub failed: bool,
}

pub(crate) fn apply_summary(
    store: &Store,
    conversation: &str,
    provider: &dyn AiProvider,
    provider_name: &str,
    provider_basis: &str,
    model: &str,
    budget: usize,
    context: &mut Vec<ContextMessage>,
) -> Result<SummaryProgress> {
    let started = Instant::now();
    let _scope = super::generation::ExecutionScope::enter(store);
    let basis = crate::storage::knowledge::content_hash(
        &context
            .iter()
            .map(|m| m.content.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
    );
    // The history basis is the logical background task. Retries and process
    // restarts resume its immutable bundle; foreground runs inherit their own.
    let _prompt_scope = store.prompt_scope(
        "background_task",
        &format!("summary:{conversation}:{provider_basis}:{STRATEGY}:{basis}"),
    )?;
    if budget == 0 {
        return Ok(SummaryProgress {
            requests: 0,
            cache_hits: 0,
            failed: false,
        });
    }
    super::budget::validate_context_exchanges(context)?;
    let tokens: usize = context
        .iter()
        .filter(|message| {
            matches!(
                message.segment.purpose,
                SegmentPurpose::History | SegmentPurpose::Summary
            )
        })
        .map(|message| super::budget::text_tokens(model, &message.content) + 8)
        .sum();
    if tokens <= budget {
        return Ok(SummaryProgress {
            requests: 0,
            cache_hits: 0,
            failed: false,
        });
    }
    let history = store.list_messages(conversation)?;
    let expected = store.active_page_mark(conversation)?;
    let mounted = expected.clone().filter(|mark| {
        let identity = content_hash(&mark.summary_node_id);
        context.iter().any(|message| {
            message.segment.purpose == SegmentPurpose::Summary
                && message.segment.identity_hash.as_ref() == Some(&identity)
        })
    });
    let start = mounted
        .as_ref()
        .and_then(|mark| {
            history
                .iter()
                .position(|m| m.id == mark.boundary_message_id)
        })
        .map_or(0, |index| index + 1);
    let costs: Vec<_> = history[start..]
        .iter()
        .map(|message| super::budget::text_tokens(model, &message.content) + 8)
        .collect();
    let allowance = (budget / 4).clamp(256, 2400);
    let mut cutoff = history[start..]
        .iter()
        .rposition(|message| message.role == "user")
        .unwrap_or(0);
    let mut retained: usize = costs[cutoff..].iter().sum();
    for previous in (0..cutoff)
        .rev()
        .filter(|index| history[start + index].role == "user")
    {
        let cost: usize = costs[previous..cutoff].iter().sum();
        if retained.saturating_add(cost) > budget.saturating_sub(allowance) {
            break;
        }
        retained += cost;
        cutoff = previous;
    }
    if cutoff == 0 {
        return Ok(SummaryProgress {
            requests: 0,
            cache_hits: 0,
            failed: false,
        });
    }
    let selected = &history[start..start + cutoff];
    let selected_tokens: usize = costs[..cutoff].iter().sum();
    // A tiny prefix cannot pay for a structured summary and its provenance.
    // In particular, an oversized current question must not trigger pointless
    // summary requests for a few short earlier messages.
    if selected_tokens < 512 {
        return Ok(SummaryProgress {
            requests: 0,
            cache_hits: 0,
            failed: false,
        });
    }
    let selected_ids: HashSet<_> = selected
        .iter()
        .map(|message| content_hash(&message.id))
        .collect();
    let complete_originals = selected.iter().all(|original| {
        context.iter().any(|message| {
            message.segment.identity_hash.as_deref() == Some(content_hash(&original.id).as_str())
                && ((message.role == original.role && message.content == original.content)
                    || (message.segment.purpose == SegmentPurpose::BudgetNotice
                        && store.context_evidence("message", &original.id).is_ok_and(
                            |dependencies| store.validate_context_evidence(&dependencies).is_err(),
                        )))
                && message.tool_calls.as_ref().is_none_or(Vec::is_empty)
                && message.tool_call_id.is_none()
        })
    });
    // A pre-clipped or protocol-normalized context is not silently relabelled as
    // full source coverage. The caller must pass uncompressed stored messages.
    if !complete_originals {
        return Ok(SummaryProgress {
            requests: 0,
            cache_hits: 0,
            failed: false,
        });
    }
    let mut builder = Builder {
        store,
        conversation,
        provider,
        provider_name,
        provider_basis,
        model,
        started: std::time::Instant::now(),
        requests: 0,
        cache_hits: 0,
    };
    let mut failed_flag = false;
    super::generation::event(store, "phase", json!({"phase":"summarizing"}))?;
    let result = (|| -> Result<(ContextMessage, String, bool)> {
        validate_history_path(&history)?;
        let mut node = builder.build(selected)?;
        let mut publish = true;
        if let Some(mark) = &mounted {
            let previous = if mark.override_json.is_some() {
                builder.protect(mark)?
            } else {
                store
                    .summary_node_by_id(conversation, &mark.summary_node_id)?
                    .context("当前翻篇摘要不存在")?
            };
            if previous.strategy == node.strategy {
                node = builder.merge(&[previous, node], false)?;
            } else {
                publish = false;
            }
        }
        let mut replacement = checkpoint_context(store, &node)?;
        if super::budget::text_tokens(model, &replacement.content) > allowance {
            node = builder.merge(&[node], true)?;
            replacement = checkpoint_context(store, &node)?;
        }
        ensure!(
            super::budget::text_tokens(model, &replacement.content) <= allowance
                && super::budget::text_tokens(model, &replacement.content) < selected_tokens,
            "摘要和覆盖说明超过本轮摘要预算或未缩小历史"
        );
        store.validate_history_spans(conversation, &node.spans)?;
        super::generation::check(store)?;
        Ok((replacement, node.id, publish))
    })();
    super::generation::check(store)?;
    let unavailable_notice = content_hash("history-summary-unavailable");
    let is_notice = |message: &ContextMessage| {
        message.segment.purpose == SegmentPurpose::BudgetNotice
            && message.segment.identity_hash.as_ref() == Some(&unavailable_notice)
    };
    match result {
        Ok((replacement, node_id, publish)) => {
            // failed_flag 已是 false（Ok 分支）
            let replaced_mark = mounted
                .as_ref()
                .filter(|_| publish)
                .map(|mark| content_hash(&mark.summary_node_id));
            let mut rebuilt: Vec<_> = context
                .iter()
                .filter(|message| {
                    !is_notice(message)
                        && !(replaced_mark.is_some()
                            && message.segment.purpose == SegmentPurpose::Summary
                            && message.segment.identity_hash == replaced_mark)
                        && !message
                            .segment
                            .identity_hash
                            .as_ref()
                            .is_some_and(|id| selected_ids.contains(id))
                })
                .cloned()
                .collect();
            rebuilt.insert(1.min(rebuilt.len()), replacement);
            let before = provider.request_budget_report(context, None)?;
            let after = provider.request_budget_report(&rebuilt, None)?;
            if let (Some(before), Some(after)) = (&before, &after) {
                ensure!(
                    after.input_tokens_before < before.input_tokens_before,
                    "摘要未缩小实际序列化请求，拒绝安装"
                );
            }
            let boundary = selected.last().map(|message| message.id.clone());
            if let Some(boundary) = boundary.filter(|_| publish) {
                store.install_page_checkpoint(
                    conversation,
                    &boundary,
                    &node_id,
                    expected.as_ref(),
                )?;
            }
            *context = rebuilt;
            if let (Some(before), Some(after)) = (before, after) {
                metrics::record(
                    store,
                    conversation,
                    "history",
                    &before,
                    &after,
                    started.elapsed(),
                )?;
            }
            super::generation::event(
                store,
                "summary_ready",
                json!({"requests":builder.requests,"cache_hits":builder.cache_hits,"covered_messages":selected.len(),"strategy":STRATEGY,"summary_node_id":node_id,"covered_message_ids":selected.iter().map(|m| &m.id).collect::<Vec<_>>()}),
            )?;
        }
        Err(error) => {
            failed_flag = true;
            // 事件 detail 同步进日志通道：手机上事件表不可直接查，
            // 没有 logcat 就只能猜（issue 2026-10-31 实测）。
            crate::logging::log_always(&format!("[summary] 摘要不可用：{error:#}"));
            // Completed leaf nodes remain reusable; an incomplete root is never
            // injected. P0-a（2026-10-19 档案）：此前真实错误被丢弃，一个
            // 确定性 bug 伪装成「偶发不可用」每轮重试数周。归并/校验错误
            // 是结构性信息（节点数、span 边界、校验名），截断后入事件供
            // 健康巡检分组定位；不记录用户原文，也不进对话内容。
            let detail: String = {
                let mut text = error.to_string();
                if text.chars().count() > 500 {
                    text = text.chars().take(500).collect();
                }
                text
            };
            context.retain(|message| !is_notice(message));
            context.push(
                ContextMessage::new(
                    "system",
                    store.render_execution_instruction("summary_unavailable", &[])?,
                )
                .with_segment(
                    SegmentPurpose::BudgetNotice,
                    SegmentOrigin::Application,
                    Some("history-summary-unavailable"),
                    OmissionPolicy::Required,
                ),
            );
            super::generation::event(
                store,
                "summary_unavailable",
                json!({"requests":builder.requests,"cache_hits":builder.cache_hits,"reason":"incomplete_or_invalid_basis","detail":detail,"strategy":STRATEGY}),
            )?;
        }
    }
    let failed = failed_flag;
    let progress = SummaryProgress {
        requests: builder.requests,
        cache_hits: builder.cache_hits,
        failed,
    };
    Ok(progress)
}

#[cfg(test)]
mod tests;

mod preheat;

pub(crate) use preheat::background_preheat;
#[cfg(test)]
pub(crate) use preheat::background_preheat_with;
