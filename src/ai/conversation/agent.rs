//! 工具调用 agent 循环：多轮调用/协议修补（实体平移）。
use super::continuity::{FollowUp, progress_fallback, unhelpful_failure_reply};
use super::*;
use crate::ai::provider::{AiProvider, AiReply};
use crate::ai::tool::{ToolPolicy, ToolRegistry, ToolResultMsg, ToolRuntime, ToolSpec};
use crate::storage::Store;
use anyhow::Result;

/// 一轮工具调用之后还会追加的内容（收尾指令、本轮行为清单、工具结果的
/// 协议外衣）与估算误差，从工具结果预算里预先留出的余量（估算 token）。
const FOLLOW_UP_RESERVE_TOKENS: usize = 2048;
const TOOL_RESULT_TARGET_TOKENS: usize = 6144;

fn batch_reserve(
    provider: &dyn AiProvider,
    registry: &ToolRegistry,
    calls: &[ToolCall],
    context: &[ContextMessage],
    tools: Option<&[ToolSpec]>,
) -> Result<usize> {
    let minimum = provider
        .request_budget_report(context, tools)?
        .map_or(0, |report| {
            super::tool_budget::floors(registry, calls, &report.model)
                .iter()
                .sum::<usize>()
        });
    Ok(minimum.saturating_add(FOLLOW_UP_RESERVE_TOKENS))
}

/// 本轮每个工具调用的结果最多可占用多少输入预算（估算 token）及计数所用
/// 的模型。`probe` 是下一次请求的形状：含本轮 assistant 调用与空的结果占位。
/// provider 不提供传输预算、或量不出来时返回 None，工具按各自的默认上限返回。
fn result_budget(
    provider: &dyn AiProvider,
    store: &Store,
    probe: &mut Vec<ContextMessage>,
    tools: Option<&[ToolSpec]>,
    calls: usize,
) -> Result<Option<(usize, String)>> {
    let budget = result_headroom(provider, probe, tools, calls)?;
    let limit = store.context_budget_settings()?.tool_result_limit;
    Ok(budget.map(|(available, model)| {
        (
            limit.map_or(available, |n| available.min(n as usize)),
            model,
        )
    }))
}

fn result_headroom(
    provider: &dyn AiProvider,
    probe: &mut Vec<ContextMessage>,
    tools: Option<&[ToolSpec]>,
    calls: usize,
) -> Result<Option<(usize, String)>> {
    provider.reserve_tool_results(
        probe,
        tools,
        TOOL_RESULT_TARGET_TOKENS * calls.clamp(1, 4) + FOLLOW_UP_RESERVE_TOKENS,
    )?;
    Ok(provider
        .input_headroom(probe, tools)?
        .map(|(tokens, model)| (tokens.saturating_sub(FOLLOW_UP_RESERVE_TOKENS), model)))
}

/// 文本协议下随请求附带的工具清单提示。
fn text_tool_prompt(
    registry: &ToolRegistry,
    allow_record_event: bool,
    enabled_tools: &std::collections::HashSet<String>,
    status_only: bool,
) -> ContextMessage {
    let specs = tool_specs(registry, allow_record_event, enabled_tools, status_only);
    ContextMessage::new("system", registry.localized_prompt_for_specs(&specs)).with_segment(
        SegmentPurpose::ToolProtocol,
        SegmentOrigin::Application,
        Some("text-tool-protocol"),
        OmissionPolicy::Required,
    )
}

fn tool_specs(
    registry: &ToolRegistry,
    allow_record_event: bool,
    enabled_tools: &std::collections::HashSet<String>,
    status_only: bool,
) -> Vec<ToolSpec> {
    let mut specs = registry.provider_specs_partitioned(allow_record_event, enabled_tools);
    if let Some(meta) = registry.meta_spec() {
        specs.push(meta);
    }
    specs.retain(|spec| {
        !status_only
            || registry
                .get(&spec.name)
                .is_some_and(|t| t.policy() == ToolPolicy::Read)
    });
    specs
}

struct Activation {
    text: String,
    enabled: std::collections::HashSet<String>,
}

fn plan_activations(
    registry: &ToolRegistry,
    calls: &[ToolCall],
    enabled: &std::collections::HashSet<String>,
) -> Vec<Option<Activation>> {
    let mut proposed = enabled.clone();
    calls
        .iter()
        .map(|call| {
            if call.name != "enable_tools" {
                return None;
            }
            let skills = call.arguments["skills"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect::<Vec<_>>();
            let text = registry.enable_result(&skills, &mut proposed);
            Some(Activation {
                text,
                enabled: proposed.clone(),
            })
        })
        .collect()
}

/// Agent 循环结果
pub(crate) struct AgentOutcome {
    pub(crate) content: String,
    pub(crate) prompt_tokens: u64,
    pub(crate) completion_tokens: u64,
    pub(crate) model: Option<String>,
    /// 诊断：本次循环实际消耗的轮数（1..=MAX_TOOL_ROUNDS），供空回复兜底文案说明重试过几次。
    pub(crate) rounds_used: usize,
    /// 诊断：因上游返回空 content 而额外重发的次数。
    pub(crate) empty_retries: usize,
}
/// Agent 循环：最多 MAX_TOOL_ROUNDS 轮。
/// - 首轮尝试原生 tool-calling（带 tools 清单）；失败则回落文本协议重试一次。
/// - 原生返回 tool_calls → 回传 assistant(tool_calls) + 追加 tool 结果，进入下一轮。
/// - 纯文本但含可解析调用 → 执行并进入下一轮。
/// - 疑似想调但格式未知 → 回炉重发（最多 MAX_PROTOCOL_REPAIRS 次），绝不静默吞掉。
/// - 无工具调用 → 写声明核验（标题→查库→本轮时间窗）→ 收敛，返回最终文本。
/// Provider failover never removes an already committed event. Fixed input
/// identities and durable results make retries idempotent instead of destructive.
pub(crate) fn run_agent_loop(
    provider: &dyn AiProvider,
    provider_name: &str,
    context: &mut Vec<ContextMessage>,
    registry: &ToolRegistry,
    store: &Store,
    conversation_id: &str,
    turn_start: chrono::DateTime<chrono::Utc>,
) -> Result<AgentOutcome> {
    run_agent_loop_inner(
        provider,
        provider_name,
        context,
        registry,
        store,
        conversation_id,
        turn_start,
    )
}
pub(crate) fn assistant_continuation(reply: AiReply) -> ContextMessage {
    let mut message = ContextMessage::new("assistant", reply.content);
    message.reasoning_content = reply.reasoning_content;
    message
}

/// Publish configured deferred search capability independently of intent keywords.
/// This describes availability, not permission to ignore an explicit no-search request.
pub(crate) fn note_web_search_intent(
    context: &mut Vec<ContextMessage>,
    registry: &ToolRegistry,
    store: &Store,
) -> Result<()> {
    let search_enabled = store.web_search_config()?.enabled;
    if search_enabled
        && registry.is_deferred("web_search")
        && registry.defer_tools()
    {
        context.push(ContextMessage::new(
            "system",
            store.render_execution_instruction("search_deferred", &[])?,
        ));
        return Ok(());
    }
    let Some(last_user) = context.iter().rev().find(|m| m.role == "user") else {
        return Ok(());
    };
    let Some(signal) = crate::web_search::search_signal(&last_user.content) else {
        return Ok(());
    };
    use crate::web_search::SearchSignal;
    let key = match signal {
        SearchSignal::Direct => (!search_enabled).then_some("search_disabled"),
        SearchSignal::Timely => Some("search_timely"),
    };
    let note = key
        .map(|key| store.render_execution_instruction(key, &[]))
        .transpose()?;
    if let Some(note) = note {
        debug_eprintln!("[agent] web_search 意图命中（{signal:?}）→ 注入前置提示");
        context.push(ContextMessage::new("system", note));
    }
    Ok(())
}
pub(crate) fn run_agent_loop_inner(
    provider: &dyn AiProvider,
    provider_name: &str,
    context: &mut Vec<ContextMessage>,
    registry: &ToolRegistry,
    store: &Store,
    conversation_id: &str,
    turn_start: chrono::DateTime<chrono::Utc>,
) -> Result<AgentOutcome> {
    super::summary::tool_prefix::restore(store, conversation_id, context, provider, provider_name)?;
    let conversation = store.get_conversation(conversation_id)?;
    let is_knowledge_mentor = conversation.as_ref().is_some_and(|conversation| {
        conversation.assistant_mode == "knowledge_mentor" || conversation.wiki_page_slug.is_some()
    });
    let input_already_recorded = store
        .latest_event_id_for_conversation(conversation_id)?
        .is_some();
    let followup = FollowUp::load(store, conversation_id)?;
    let has_pending = !store
        .pending_actions_for_conversation(conversation_id)?
        .is_empty();
    let status_only = followup
        .as_ref()
        .is_some_and(|f| !f.unresolved || has_pending);
    let verification_start = followup
        .as_ref()
        .and_then(|f| f.request_started_at)
        .unwrap_or(turn_start);
    let allow_record_event = !is_knowledge_mentor && !input_already_recorded && followup.is_none();
    let mut protocol: Option<ToolProtocol> = None;
    let mut content = String::new();
    let mut prompt_tokens: u64 = 0;
    let mut completion_tokens: u64 = 0;
    let mut model: Option<String> = None;
    let mut results: Vec<crate::ai::tool::ToolResultMsg> = Vec::new();
    // 延迟加载：本轮 agent 循环内已启用完整 schema 的工具名（enable_tools 登记）。
    let mut enabled_tools: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut must_finalize = false;
    // 协议修复预算：疑似调用但未知格式时的回炉次数（与轮数上限独立，双保险防死循环）
    let mut resampled_batch = false;
    let mut repairs_used = 0usize;
    // 2026-10-08：写声明核验不再要求「用户先说写意图」前置，
    // writes_requested 变量与 user_requested_write 函数随之删除。
    let mut claim_repaired = false;
    // 收敛前接地重发的一次性闸门（防 finalizing 空转，见收敛段注释）。
    let mut grounding_retried = false;
    // 第二次空头预告直接进入最终答复阶段；不能因修复预算用完而放行预告。
    let mut promise_repaired = false;
    // 空回复重发：上游返回空 content 时消耗一轮预算重试，而不是把空串当答案收敛。
    let mut empty_retries_used = 0usize;
    let mut rounds_used = 0usize;
    let tool_names = registry.all_names();
    note_web_search_intent(context, registry, store)?;

    // Explicit library requests own a durable allowance before any main or
    // derived generation. Normal chat retains its existing round bound.
    let original_question = followup
        .as_ref()
        .filter(|f| f.unresolved)
        .map(|f| f.request.clone())
        .or_else(|| {
            context
                .iter()
                .rev()
                .find(|m| m.role == "user")
                .map(|m| m.content.clone())
        })
        .unwrap_or_default();
    let lower = original_question.to_lowercase();
    let reading_mode = requested_knowledge_reading_mode(&original_question);
    let knowledge_query = !status_only && is_knowledge_query(&lower, reading_mode);
    let mut knowledge_task = if knowledge_query {
        Some(crate::knowledge::query_summary::Allowance::for_query(
            store,
            conversation_id,
            &original_question,
            reading_mode,
            &[],
        )?)
    } else {
        None
    };
    let _knowledge_scope = knowledge_task.as_ref().map(|task| task.enter(store));
    let _knowledge_exit = knowledge_task.as_ref().map(|task| task.track_exit(store));
    let max_rounds = if knowledge_query { 8 } else { MAX_TOOL_ROUNDS };
    let mut summary_supplied = false;
    let mut evidence_seen = std::collections::HashSet::new();
    let mut unchanged_rounds = 0;
    let mut evidence_repair_used = false;
    let mut evidence_gap_read_used = false;
    let mut evidence_gap_read_complete = true;
    let mut answer_repair_context: Option<Vec<ContextMessage>> = None;
    let mut answer_review_passed = false;
    let mut answer_materials_complete = false;

    for _round in 0..max_rounds {
        super::generation::check(store)?;
        if context.iter().any(|m| m.sampled_time.is_some()) {
            super::time_context::refresh_current_time(context, &super::time_context::SystemClock);
        }
        rounds_used = _round + 1;
        // Supply summaries after discovery, before the next answer request.
        // Selection starts from the original question, never predetermined slugs.
        if knowledge_query && !summary_supplied && _round > 0 {
            let mut probe = context.clone();
            let budget = result_budget(provider, store, &mut probe, None, 1)?;
            let result = crate::knowledge::synthesis::summarize_query(
                store,
                conversation_id,
                &crate::knowledge::synthesis::Channel {
                    provider,
                    provider_name,
                    result_budget: budget
                        .as_ref()
                        .map(|(tokens, model)| (*tokens, model.as_str())),
                },
                &crate::knowledge::synthesis::Request {
                    question: original_question.clone(),
                    sub_questions: vec![original_question.chars().take(300).collect()],
                    page_slugs: vec![],
                    queries: followup
                        .as_ref()
                        .filter(|f| !f.additional_queries.is_empty())
                        .map(|f| {
                            std::iter::once(original_question.chars().take(300).collect())
                                .chain(f.additional_queries.clone())
                                .take(4)
                                .collect()
                        })
                        .unwrap_or_default(),
                },
                reading_mode,
            );
            super::generation::check(store)?;
            let (success, receipt) = match result {
                Ok(receipt) => (true, receipt),
                Err(error) => (false, format!("knowledge_summary_incomplete: {error}")),
            };
            *context = probe;
            context.push(ContextMessage::new(
                "system",
                store.render_execution_instruction(
                    "tool_result",
                    &[
                        ("name", "synthesize_knowledge".into()),
                        ("result", receipt.clone()),
                    ],
                )?,
            ));
            results.push(ToolResultMsg {
                exchange_id: None,
                id: uuid::Uuid::new_v4().to_string(),
                call_name: "synthesize_knowledge".into(),
                content: receipt,
                success,
                error_kind: None,
            });
            if success {
                if let Some(followup) = followup
                    .as_ref()
                    .filter(|f| !f.additional_queries.is_empty())
                {
                    let queries = followup.additional_queries.join("、");
                    context.push(ContextMessage::new(
                        "system",
                        format!("这是对已有知识查询结果的补充资料修正。新增资料标题为：{queries}。必须在本次回答中明确说明这些新增资料是否相关，并在相关时直接引用其 source slug 和原文支持的具体限制；不要只重复旧答案，也不要因为旧答案存在就省略新增资料。只写新增资料能够证明的内容；若它与旧答案无关，要明确说明不纳入的原因。"),
                    ));
                }
                context.push(ContextMessage::new("system", "Knowledge-query answer stage: the preceding synthesize_knowledge receipt is an actual local read result. Use its knowledge_page_summaries or knowledge_summary_tree together with knowledge_summary_constraints to answer the original request now, retaining conditions, limitations, disagreements and source references. Attribute each condition or limitation to the source that states it. A restriction in one source must remain source-specific unless other supplied sources support it. Cite the source of every distinct restriction; do not merge a single case into a universal rule. In the body, describe unique restrictions as observations about that named source only, for example: Source A restricts its own case to weekends; this does not establish a generally better publishing time. A data-retention requirement stated only by Source B belongs only to that source. Do not call an individual source's requirement something all sources support. Use a short, source-attributed tutorial with an explicit scope statement. An observation, condition or personal practice from one source is not a platform policy. Recommendations for this user must stay within the source evidence; do not append plausible benefits such as more interaction, efficiency, quality or follower growth unless that effect is actually in the material, and attribute any reported effect as the source's own claim. Do not add causal benefits or verified effectiveness to the summary. Read additional original text only for a specific missing detail. If some sources are incomplete, answer from available evidence and name the gaps. Do not infer that local material is unavailable from an earlier protocol failure; consult the current receipt."));
            }
            summary_supplied = true;
        }
        if let Some(task) = &mut knowledge_task {
            let mut advanced = false;
            for result in results.iter().filter(|result| result.success) {
                let signature = crate::storage::knowledge::content_hash(&format!(
                    "{}\n{}",
                    result.call_name, result.content
                ));
                advanced |= evidence_seen.insert(signature);
            }
            if _round > 0 {
                unchanged_rounds = if advanced { 0 } else { unchanged_rounds + 1 };
            }
            task.progress(store, _round + 1, unchanged_rounds)?;
        }
        let finalizing = must_finalize || unchanged_rounds >= 2 || _round == max_rounds - 1;
        if finalizing {
            context.push(ContextMessage::new(
                "system",
                store.render_execution_instruction("final_answer", &[])?,
            ));
            // 接地注入（治本）：把本轮行为事实（工具成败 + 库内新增）摆进上下文，
            // 模型看着清单复述，无需靠词表猜它是否撒谎。
            context.push(ContextMessage::new(
                "system",
                turn_grounding(
                    store,
                    registry,
                    conversation_id,
                    &results,
                    verification_start,
                )?,
            ));
        }
        if protocol == Some(ToolProtocol::Text) {
            text_protocol_history(store, context)?;
        }
        // The provider checks the full serialized request, including tools, below.
        let wants_native = match &protocol {
            Some(ToolProtocol::Native) => true,
            Some(ToolProtocol::Text) => false,
            None => true,
        };
        let tools = if wants_native && !finalizing && answer_repair_context.is_none() {
            Some(tool_specs(
                registry,
                allow_record_event,
                &enabled_tools,
                status_only,
            ))
        } else {
            None
        };

        let repairing_answer = answer_repair_context.is_some();
        let has_protocol_prompt =
            protocol == Some(ToolProtocol::Text) && !finalizing && !repairing_answer;
        if has_protocol_prompt {
            context.push(text_tool_prompt(
                registry,
                allow_record_event,
                &enabled_tools,
                status_only,
            ));
        }
        if _round == 0 {
            super::tool_budget::fit_restored_results(
                store,
                conversation_id,
                registry,
                provider,
                context,
                tools.as_deref(),
            )?;
        }
        let preparation = super::summary::coordinator::prepare(
            store,
            conversation_id,
            provider,
            provider_name,
            context,
            tools.as_deref(),
            0,
        );
        let protocol_prompt = if has_protocol_prompt {
            context
                .iter()
                .rposition(|message| {
                    message.segment.identity_hash.as_deref()
                        == Some(
                            crate::storage::knowledge::content_hash("text-tool-protocol").as_str(),
                        )
                })
                .map(|position| context.remove(position))
        } else {
            None
        };
        preparation?;
        let mut request_context = answer_repair_context
            .take()
            .unwrap_or_else(|| context.clone());
        if let Some(protocol_prompt) = protocol_prompt {
            request_context.push(protocol_prompt);
        }
        // Only a completed tool exchange creates a steering boundary. Inputs
        // arriving during a plain answer remain queued, never silently appended.
        if _round > 0 && !results.is_empty() {
            if let Some(supplement) = super::supplements::inject_next(
                store,
                conversation_id,
                provider,
                &request_context,
                tools.as_deref(),
            )? {
                request_context.push(supplement.clone());
                context.push(supplement);
            }
        }
        super::memory::refresh_recalled_context(store, conversation_id, &mut request_context)?;
        super::memory::claims::refresh(store, conversation_id, &mut request_context)?;
        super::memory::history::refresh(store, conversation_id, &mut request_context);
        let reply = match super::generation::request(
            store,
            provider,
            provider_name,
            request_context,
            tools.as_deref(),
        ) {
            Ok(r) => r,
            Err(e) => {
                super::generation::check(store)?;
                if knowledge_query
                    && e.chain()
                        .any(|cause| cause.to_string().contains("knowledge_query_task_limit"))
                {
                    if let Some(task) = &mut knowledge_task {
                        task.answer_failure(store, "task_budget_exhausted")?;
                    }
                    break;
                }
                // Local budget failures are not evidence of protocol incompatibility.
                if e.downcast_ref::<super::budget::RequestBudgetError>()
                    .is_some()
                    || e.chain()
                        .any(|cause| cause.is::<super::generation::ExecutionLimit>())
                    || e.downcast_ref::<super::provider::ObservedRequestFailure>()
                        .is_some()
                {
                    return Err(e);
                }
                if finalizing {
                    debug_eprintln!(
                        "[agent] provider「{provider_name}」final response failed, report known progress: {e}"
                    );
                    break;
                }
                // 网关/上游暂时失败时不要把同一上下文改成纯文本协议；
                // 直接交给外层 provider 轮换，避免重复请求和协议状态污染。
                if is_transient_provider_error(&e) {
                    debug_eprintln!(
                        "[agent] provider「{provider_name}」上游暂时失败，交给下一个 provider：{e:#}"
                    );
                    return Err(e);
                }
                // 原生协议失败（首次尝试 or 已锁定原生）→ 回落到纯文本协议重试一次：
                // 首轮可能是模型/网关不支持 tools 字段；后续轮可能是原生 tool_calls
                // 回传校验失败（如 arguments 字节不一致）。历史里已有上下文，文本模式仍能组织最终回答。
                if !matches!(protocol, Some(ToolProtocol::Text)) {
                    protocol = Some(ToolProtocol::Text);
                    context.push(ContextMessage::new(
                        "system",
                        store.render_execution_instruction("text_protocol", &[])?,
                    ));
                    debug_eprintln!(
                        "[agent] provider「{provider_name}」round={_round} 请求失败({e:#})，下一轮使用文本工具协议"
                    );
                    // 回退前小退避：原生协议刚软失败，紧随的文本重试可能命中
                    // 同一瞬限流；仅首次硬失败后触发，成功路径零开销（P2 backoff）。
                    super::generation::pause(
                        store,
                        std::time::Duration::from_millis(PROTOCOL_FALLBACK_SLEEP_MS),
                    )?;
                    continue;
                } else {
                    debug_eprintln!(
                        "[agent] provider「{provider_name}」纯文本协议请求也失败：{e:#}"
                    );
                    return Err(e);
                }
            }
        };
        // Account and diagnose every HTTP response before choosing a retry.
        if let Some(u) = &reply.usage {
            prompt_tokens += u.prompt_tokens;
            completion_tokens += u.completion_tokens;
        }
        if reply.model.is_some() {
            model = reply.model.clone();
        }
        debug_eprintln!(
            "[agent] provider「{provider_name}」round={_round} protocol={:?} offered_tools={} finalizing={finalizing} content_len={} reasoning_len={} tool_calls={} finish_reason={:?} model={:?} prompt_tokens={} completion_tokens={}",
            protocol,
            tools.as_ref().map_or(0, Vec::len),
            reply.content.chars().count(),
            reply
                .reasoning_content
                .as_ref()
                .map_or(0, |r| r.chars().count()),
            reply.tool_calls.len(),
            reply.finish_reason,
            reply.model,
            reply.usage.as_ref().map_or(0, |u| u.prompt_tokens),
            reply.usage.as_ref().map_or(0, |u| u.completion_tokens)
        );
        if missing_tool_call_response(&reply) {
            debug_eprintln!(
                "[agent] round={_round} 响应声明调用工具但缺少调用内容，本次未执行工具"
            );
            if finalizing {
                break;
            }
            if protocol != Some(ToolProtocol::Text) {
                protocol = Some(ToolProtocol::Text);
                context.push(ContextMessage::new(
                    "system",
                    store.render_execution_instruction("text_protocol", &[])?,
                ));
                debug_eprintln!("[agent] 下一轮切换文本工具协议，本次循环不再启用原生 tools");
            } else {
                must_finalize = true;
                debug_eprintln!("[agent] 文本工具协议仍返回不完整响应，下一轮只报告实际结果");
            }
            continue;
        }

        anyhow::ensure!(
            reply.finish_reason.as_deref() != Some("length"),
            "模型输出达到上限，本轮未完整生成；未执行截断响应中的工具调用"
        );

        let (mut clean, calls) = parse_tool_call_envelope(&reply.content);
        let native = !reply.tool_calls.is_empty();
        let proposed = if native { &reply.tool_calls } else { &calls };
        let mut admitted = None;
        if !proposed.is_empty() && !finalizing {
            let activations = plan_activations(registry, proposed, &enabled_tools);
            let next_enabled = activations
                .iter()
                .flatten()
                .last()
                .map_or(&enabled_tools, |a| &a.enabled);
            let admission = (|| -> Result<_> {
                let reserve =
                    batch_reserve(provider, registry, proposed, context, tools.as_deref())?;
                super::summary::coordinator::prepare(
                    store,
                    conversation_id,
                    provider,
                    provider_name,
                    context,
                    tools.as_deref(),
                    reserve,
                )?;
                let mut probe = context.clone();
                let next_specs = (native && _round + 2 < max_rounds)
                    .then(|| tool_specs(registry, allow_record_event, next_enabled, status_only));
                if native {
                    probe.push(ContextMessage::assistant_with_tool_calls(
                        reply.content.clone(),
                        proposed.clone(),
                        reply.reasoning_content.clone(),
                    ));
                    probe.extend(
                        proposed.iter().map(|call| {
                            ContextMessage::tool_result(call.id.clone(), String::new())
                        }),
                    );
                } else {
                    probe.push(ContextMessage::new("assistant", reply.content.clone()));
                    for call in proposed {
                        probe.push(ContextMessage::new(
                            "system",
                            store.render_execution_instruction(
                                "tool_result",
                                &[("name", call.name.clone()), ("result", String::new())],
                            )?,
                        ));
                    }
                    probe.push(text_tool_prompt(
                        registry,
                        allow_record_event,
                        next_enabled,
                        status_only,
                    ));
                }
                let budget =
                    result_headroom(provider, &mut probe, next_specs.as_deref(), proposed.len())?;
                super::generation::event(
                    store,
                    "tool_result_budget",
                    serde_json::json!({
                        "protocol":if native {"native"} else {"text"},"calls":proposed.len(),
                        "batch_headroom":budget.as_ref().map(|(n,_)| n),"model":budget.as_ref().map(|(_,m)|m)
                    }),
                )?;
                super::tool_budget::BatchBudget::for_calls(
                    store,
                    registry,
                    proposed,
                    budget,
                    &activations
                        .iter()
                        .map(|a| a.as_ref().map(|a| a.text.as_str()))
                        .collect::<Vec<_>>(),
                )
            })();
            match admission {
                Ok(batch) => admitted = Some((activations, batch)),
                Err(error) if error.is::<crate::ai::budget::RequestBudgetError>() => {
                    let readonly = proposed.iter().all(|c| {
                        registry.get(&c.name).is_some_and(|t| {
                            t.policy() == ToolPolicy::Read
                                && c.name != "synthesize_knowledge"
                                && c.name != "web_search"
                        })
                    });
                    let names = proposed
                        .iter()
                        .take(12)
                        .map(|c| c.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    super::generation::event(
                        store,
                        "tool_batch_deferred",
                        serde_json::json!({"tools":names,"calls":proposed.len(),"reason":error.to_string()}),
                    )?;
                    if readonly && !resampled_batch && _round + 2 < max_rounds {
                        resampled_batch = true;
                        context.push(ContextMessage::new("system", format!("The proposed read batch ({names}) exceeds the next request's available budget. No call in that batch ran. Select a single smaller read or answer with the verified evidence and the gap.")));
                        continue;
                    }
                    let completed = results
                        .iter()
                        .filter_map(|r| {
                            r.exchange_id
                                .as_ref()
                                .map(|id| format!("{} ({id})", r.call_name))
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    content = if store.run_language()?.response.locale == "en" {
                        format!(
                            "The result budget could not fit the proposed batch. These operations remain outstanding: {names}."
                        )
                    } else {
                        format!("当前结果额度不足，这一批尚未执行。待处理的工具为 {names}。")
                    };
                    if !completed.is_empty() {
                        content.push_str(&format!(
                            "\n{} {completed}",
                            if store.run_language()?.response.locale == "en" {
                                "Recorded receipts:"
                            } else {
                                "此前已记录的回执："
                            }
                        ));
                    }
                    break;
                }
                Err(error) => return Err(error),
            }
        }
        // 原生 tool-calls：回传 assistant(tool_calls) + 工具结果
        if !reply.tool_calls.is_empty() {
            // Even a model ignoring the finalization instruction cannot start
            // another action, through either protocol.
            if finalizing {
                break;
            }
            if protocol != Some(ToolProtocol::Text) {
                protocol = Some(ToolProtocol::Native);
            }
            let (activations, mut batch) = admitted.take().expect("native calls admitted");
            context.push(ContextMessage::assistant_with_tool_calls(
                reply.content.clone(),
                reply.tool_calls.clone(),
                reply.reasoning_content.clone(),
            ));
            for (call, activation) in reply.tool_calls.iter().zip(activations) {
                let budget = batch.as_mut().map(|batch| batch.allocate());
                let mut charge = |content: &str| -> Result<()> {
                    if let (Some(b), Some((quota, _))) = (&mut batch, &budget) {
                        b.charge(content, *quota)?;
                    }
                    Ok(())
                };
                let runtime = ToolRuntime {
                    provider: Some((provider, provider_name)),
                    result_budget: budget
                        .as_ref()
                        .map(|(tokens, model)| (*tokens, model.as_str())),
                };
                if let Some(body) = call.arguments.get("content_md").and_then(|v| v.as_str()) {
                    crate::knowledge::workflows::record_generation(
                        store,
                        conversation_id,
                        body,
                        reply.model.as_deref(),
                    )?;
                }
                if let Some(Activation { text, enabled }) = activation {
                    charge(&text)?;
                    enabled_tools = enabled;
                    context.push(ContextMessage::tool_result(call.id.clone(), text.clone()));
                    results.push(ToolResultMsg::ok(call, text));
                    continue;
                }
                // R2A 守卫：MCP 工具默认延迟加载，未启用（enable_tools 登记）
                // 不执行，回错指路（与内置延迟工具对称）。
                if call.name.starts_with(super::mcp::MCP_PREFIX)
                    && !enabled_tools.contains(&call.name)
                {
                    let text = store.render_execution_instruction(
                        "mcp_disabled",
                        &[("name", call.name.clone())],
                    )?;
                    charge(&text)?;
                    context.push(ContextMessage::tool_result(call.id.clone(), text.clone()));
                    results.push(ToolResultMsg::err(call, text));
                    continue;
                }
                let mut result = dispatch_for_turn(
                    call,
                    registry,
                    store,
                    conversation_id,
                    status_only,
                    allow_record_event,
                    &crate::knowledge::candidates_in_context(context),
                    &enabled_tools,
                    runtime,
                    context,
                )?;
                // 知识页在分页期间被后台同步/编辑时，自动丢弃旧分页游标，
                // 从当前版本开头重读一次；仍保留工具内的 hash 校验，绝不拼接
                // 两个版本的正文。这样模型不会把可恢复的竞态误报成依据撤回。
                if call.name == "get_wiki_page"
                    && !result.success
                    && result.error_kind == Some(crate::ai::tool::ToolErrorKind::Stale)
                {
                    let mut restart = call.arguments.clone();
                    if let Some(object) = restart.as_object_mut() {
                        object.insert("offset".into(), serde_json::json!(0));
                        object.remove("content_hash");
                    }
                    let retry_call = ToolCall {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        arguments: restart,
                        raw_arguments: None,
                    };
                    result = dispatch_for_turn(
                        &retry_call,
                        registry,
                        store,
                        conversation_id,
                        status_only,
                        allow_record_event,
                        &crate::knowledge::candidates_in_context(context),
                        &enabled_tools,
                        runtime,
                        context,
                    )?;
                }
                debug_eprintln!(
                    "[agent] dispatch tool={} -> {}",
                    call.name,
                    &result.content.chars().take(80).collect::<String>()
                );
                let (projection, exchange_id) = super::tool_budget::project(
                    store,
                    conversation_id,
                    registry,
                    &result,
                    budget.as_ref(),
                )?;
                charge(&projection)?;
                let mut message = ContextMessage::tool_result(call.id.clone(), projection);
                if call.name == "list_rules" && result.success {
                    message = message.with_segment(
                        super::memory::SegmentPurpose::ToolResult,
                        super::memory::SegmentOrigin::Rules,
                        Some("read-active-rules"),
                        super::memory::OmissionPolicy::Required,
                    );
                }
                if let Some(id) = &exchange_id {
                    message.evidence_dependencies = store.context_evidence("exchange", id)?;
                }
                message.exchange_id = exchange_id;
                context.push(message);
                results.push(result);
            }
            continue;
        }

        // 文本信封：assistant 原文 + 工具结果（走 system 角色，避免原生协议对 tool 角色的约束）
        if !calls.is_empty() {
            if finalizing {
                break;
            }
            let (activations, mut batch) = admitted.take().expect("text calls admitted");
            protocol = Some(ToolProtocol::Text);
            let reply_model = reply.model.clone();
            context.push(assistant_continuation(reply));
            for (call, activation) in calls.iter().zip(activations) {
                let budget = batch.as_mut().map(|batch| batch.allocate());
                let mut charge = |content: &str| -> Result<()> {
                    if let (Some(b), Some((quota, _))) = (&mut batch, &budget) {
                        b.charge(content, *quota)?;
                    }
                    Ok(())
                };
                let runtime = ToolRuntime {
                    provider: Some((provider, provider_name)),
                    result_budget: budget
                        .as_ref()
                        .map(|(tokens, model)| (*tokens, model.as_str())),
                };
                if let Some(body) = call.arguments.get("content_md").and_then(|v| v.as_str()) {
                    crate::knowledge::workflows::record_generation(
                        store,
                        conversation_id,
                        body,
                        reply_model.as_deref(),
                    )?;
                }
                if let Some(Activation { text, enabled }) = activation {
                    charge(&text)?;
                    enabled_tools = enabled;
                    context.push(ContextMessage::new(
                        "system",
                        store.render_execution_instruction(
                            "tool_result",
                            &[("name", "enable_tools".into()), ("result", text.clone())],
                        )?,
                    ));
                    results.push(ToolResultMsg::ok(&call, text));
                    continue;
                }
                // R2A 守卫（文本信封路径，同上）。
                if call.name.starts_with(super::mcp::MCP_PREFIX)
                    && !enabled_tools.contains(&call.name)
                {
                    let text = store.render_execution_instruction(
                        "mcp_disabled",
                        &[("name", call.name.clone())],
                    )?;
                    charge(&text)?;
                    context.push(ContextMessage::new(
                        "system",
                        store.render_execution_instruction(
                            "tool_result",
                            &[("name", call.name.clone()), ("result", text.clone())],
                        )?,
                    ));
                    results.push(ToolResultMsg::err(&call, text));
                    continue;
                }
                let mut result = dispatch_for_turn(
                    &call,
                    registry,
                    store,
                    conversation_id,
                    status_only,
                    allow_record_event,
                    &crate::knowledge::candidates_in_context(context),
                    &enabled_tools,
                    runtime,
                    context,
                )?;
                if call.name == "get_wiki_page"
                    && !result.success
                    && result.error_kind == Some(crate::ai::tool::ToolErrorKind::Stale)
                {
                    let mut restart = call.arguments.clone();
                    if let Some(object) = restart.as_object_mut() {
                        object.insert("offset".into(), serde_json::json!(0));
                        object.remove("content_hash");
                    }
                    let retry_call = ToolCall {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        arguments: restart,
                        raw_arguments: call.raw_arguments.clone(),
                    };
                    result = dispatch_for_turn(
                        &retry_call,
                        registry,
                        store,
                        conversation_id,
                        status_only,
                        allow_record_event,
                        &crate::knowledge::candidates_in_context(context),
                        &enabled_tools,
                        runtime,
                        context,
                    )?;
                }
                debug_eprintln!(
                    "[agent] text-protocol tool={} -> {}",
                    call.name,
                    &result.content.chars().take(80).collect::<String>()
                );
                let (projection, exchange_id) = super::tool_budget::project(
                    store,
                    conversation_id,
                    registry,
                    &result,
                    budget.as_ref(),
                )?;
                charge(&projection)?;
                let mut message = ContextMessage::new(
                    "system",
                    store.render_execution_instruction(
                        "tool_result",
                        &[("name", call.name.clone()), ("result", projection)],
                    )?,
                );
                if call.name == "list_rules" && result.success {
                    message = message.with_segment(
                        super::memory::SegmentPurpose::ToolResult,
                        super::memory::SegmentOrigin::Rules,
                        Some("read-active-rules"),
                        super::memory::OmissionPolicy::Required,
                    );
                }
                if let Some(id) = &exchange_id {
                    message.evidence_dependencies = store.context_evidence("exchange", id)?;
                }
                message.exchange_id = exchange_id;
                context.push(message);
                results.push(result);
            }
            continue;
        }

        // 疑似想调工具但严格解析器没认出来 → 回炉重发，而不是静默吞掉。
        // 原则1：该调的必须调。误报最多浪费一轮（有次数上限），漏报则工具永远不执行。
        if tool_call_attempt_detected(&reply.content, &tool_names) {
            if finalizing || repairs_used >= MAX_PROTOCOL_REPAIRS {
                break;
            }
            repairs_used += 1;
            debug_eprintln!("[agent] 疑似工具调用但无法解析，回炉重发 (repair {repairs_used})");
            context.push(assistant_continuation(reply));
            context.push(ContextMessage::new(
                "system",
                store.render_execution_instruction("protocol_repair", &[])?,
            ));
            continue;
        }

        // 写声明核验（辅助层）：回复命中声明词 → 查库验真。治本靠 finalizing 的
        // 接地注入（turn_grounding）；这层只兜「一轮收敛且措辞命中词表」的裸谎。
        // 教学/引用语境（无标题 + 零工具调用 + 无待办）不走回炉，减少误报。
        if super::claim_detection::write_claim_requires_verification(&clean, &results) {
            let titles = extract_claimed_titles(&clean);
            match verify_claimed_writes(store, conversation_id, &titles, verification_start)? {
                ClaimVerdict::Clean => {}
                verdict => {
                    if finalizing {
                        break;
                    }
                    must_finalize = claim_repaired;
                    claim_repaired = true;
                    debug_eprintln!("[agent] 写声明与库内事实不符，回炉纠正 ({verdict:?})");
                    context.push(assistant_continuation(reply));
                    context.push(ContextMessage::new(
                        "system",
                        write_claim_repair_nudge(store, conversation_id, &verdict)?,
                    ));
                    continue;
                }
            }
        }

        // 承诺回炉：只预告「接下来要做」就收敛 = 用户等一场空。逼它现在动手或直接给结果。
        // 与写声明核验同源不同向：那边抓「谎报已做完」，这边抓「预告还没做」。
        if future_promise_detected(&clean) {
            if finalizing {
                break;
            }
            must_finalize = promise_repaired;
            promise_repaired = true;
            debug_eprintln!("[agent] 只预告未动手，回炉逼它执行 (repair)");
            context.push(assistant_continuation(reply));
            context.push(ContextMessage::new(
                "system",
                store.render_execution_instruction("promise_repair", &[])?,
            ));
            continue;
        }

        // 空回复重发：上游给了空 content（200 但无正文，常见于推理模型烧光输出预算）。
        // 原来这里直接 break，空串被当成答案收敛，用户只看到一句无信息兜底。
        if clean.trim().is_empty() || unhelpful_failure_reply(&clean) {
            if finalizing {
                break;
            }
            must_finalize = empty_retries_used >= MAX_EMPTY_RETRIES;
            if !must_finalize {
                empty_retries_used += 1;
            }
            debug_eprintln!(
                "[agent] empty reply; retry={empty_retries_used} finalize_next={must_finalize}"
            );
            context.push(ContextMessage::new(
                "system",
                store.render_execution_instruction("empty_repair", &[])?,
            ));
            continue;
        }

        // 收敛前最后一道接地（治本版）：判定依据从「AI 说了什么」换成
        // 「用户要什么 + AI 做了什么」——用户明确要求写 + 本轮零工具调用 = 强制重发，
        // 不看 AI 回复措辞。2026-10-08 kimi 模式：用户说「保存为topic」，AI 贴出正文
        // 说「现在重新提交」但 tool_calls=0——它把「展示内容」当成了「执行保存」，
        // 任何词表都拦不住这种认知错误，只能从行为（零工具）+ 意图（用户要写）判定。
        // finalizing 轮不重发：轮首已注入过接地清单，再 continue 会因条件反复命中空转
        // 到轮数耗尽。grounding_retried 一次性闸门：重发后仍不动手就放行，事实留在上下文。
        let user_wants_write = context
            .iter()
            .rev()
            .find(|m| m.role == "user")
            .is_some_and(|m| user_text_wants_write(&m.content));
        if !finalizing && !grounding_retried && results.is_empty() && user_wants_write {
            grounding_retried = true;
            debug_eprintln!("[agent] 用户要求写但本轮零工具调用，强制接地重发");
            context.push(assistant_continuation(reply));
            context.push(ContextMessage::new(
                "system",
                store.render_execution_instruction(
                    "write_required",
                    &[(
                        "facts",
                        turn_grounding(
                            store,
                            registry,
                            conversation_id,
                            &results,
                            verification_start,
                        )?,
                    )],
                )?,
            ));
            must_finalize = true;
            continue;
        }

        // 收敛
        if knowledge_query && !summary_supplied {
            // A first-round prose answer has not consumed current summaries.
            continue;
        }
        if knowledge_query {
            let receipts = results
                .iter()
                .filter(|result| result.success && result.call_name == "synthesize_knowledge")
                .map(|result| result.content.clone())
                .collect::<Vec<_>>();
            match crate::knowledge::answer_check::append_source_qualifications(
                &clean,
                &receipts,
                crate::language::runtime_ui_locale().starts_with("en"),
            ) {
                Ok(qualified) => clean = qualified,
                Err(error) => {
                    if let Some(task) = &mut knowledge_task {
                        task.answer_failure(store, "answer_qualifications_budget_exhausted")?;
                    }
                    context.push(ContextMessage::new(
                        "system",
                        format!("knowledge_answer_validation: {error}"),
                    ));
                    break;
                }
            }
        }
        let link_requirements = if knowledge_query {
            let candidates = crate::knowledge::candidates_in_context(context);
            let current = crate::knowledge::select::current_candidates_scoped(
                store,
                &candidates,
                &candidates,
            )?;
            let allowed = current
                .iter()
                .flat_map(|citation| citation.sources.iter())
                .filter_map(|source| source.locator.as_deref())
                .collect::<std::collections::HashSet<_>>();
            unsupported_source_link(&clean, &allowed).then(|| serde_json::json!({
                "invalid_source_links":true,"allowed_source_links":allowed,
                "instruction":"Use only current source links. For a page without a current external locator, cite its title or wiki reference; do not invent an external URL."
            }).to_string())
        } else {
            None
        };
        if knowledge_query {
            let receipts = results
                .iter()
                .filter(|result| result.success && result.call_name == "synthesize_knowledge")
                .map(|result| result.content.clone())
                .collect::<Vec<_>>();
            let lexical = omitted_summary_constraints(&clean, &results);
            let review = {
                match crate::knowledge::answer_check::review(
                    store,
                    provider,
                    provider_name,
                    &original_question,
                    &clean,
                    &receipts,
                    lexical.as_deref(),
                ) {
                    Ok(review) => {
                        if let Some(task) = &mut knowledge_task {
                            task.answer_review(store, &clean, &review)?;
                        }
                        Some(review)
                    }
                    Err(error) => {
                        super::generation::check(store)?;
                        let reason = if unchanged_rounds >= 2
                            && error
                                .to_string()
                                .contains("knowledge_answer_evidence_missing")
                        {
                            "no_new_successful_evidence"
                        } else {
                            "answer_review_unavailable"
                        };
                        if let Some(task) = &mut knowledge_task {
                            task.answer_failure(store, reason)?;
                        }
                        context.push(assistant_continuation(reply));
                        context.push(ContextMessage::new("system", serde_json::json!({
                            "knowledge_answer_validation":"unavailable","reason":error.to_string()
                        }).to_string()));
                        content.clear();
                        break;
                    }
                }
            };
            answer_review_passed = link_requirements.is_none()
                && review.as_ref().is_some_and(|review| {
                    review.decision == crate::knowledge::answer_check::Decision::Pass
                });
            answer_materials_complete = evidence_gap_read_complete
                && !receipts.is_empty()
                && receipts.iter().all(|receipt| {
                    serde_json::from_str::<serde_json::Value>(receipt)
                        .is_ok_and(|value| value["coverage"]["status"] == "completed")
                });
            if !answer_review_passed {
                if !evidence_gap_read_used && _round + 1 < max_rounds {
                    if let Some(request) = review
                        .as_ref()
                        .and_then(|review| review.verification_request(&original_question))
                    {
                        evidence_gap_read_used = true;
                        let mut probe = context.clone();
                        let budget = result_budget(provider, store, &mut probe, None, 1)?;
                        let detail = crate::knowledge::synthesis::summarize_query(
                            store,
                            conversation_id,
                            &crate::knowledge::synthesis::Channel {
                                provider,
                                provider_name,
                                result_budget: budget
                                    .as_ref()
                                    .map(|(tokens, model)| (*tokens, model.as_str())),
                            },
                            &request,
                            "verify",
                        );
                        super::generation::check(store)?;
                        let (success, receipt) = match detail {
                            Ok(receipt) => (true, receipt),
                            Err(error) => {
                                (false, format!("knowledge_verification_incomplete: {error}"))
                            }
                        };
                        evidence_gap_read_complete = success
                            && serde_json::from_str::<serde_json::Value>(&receipt)
                                .is_ok_and(|value| value["coverage"]["status"] == "completed");
                        *context = probe;
                        context.push(ContextMessage::new(
                            "system",
                            store.render_execution_instruction(
                                "tool_result",
                                &[
                                    ("name", "synthesize_knowledge".into()),
                                    ("result", receipt.clone()),
                                ],
                            )?,
                        ));
                        results.push(ToolResultMsg {
                            exchange_id: None,
                            id: uuid::Uuid::new_v4().to_string(),
                            call_name: "synthesize_knowledge".into(),
                            content: receipt,
                            success,
                            error_kind: None,
                        });
                        context.push(ContextMessage::new("system","The answer review identified a concrete evidence gap. The preceding receipt is the one bounded automatic original-range check for this task. Answer the original request using the actual summaries and any verified excerpts; keep unread or unresolved ranges explicit. Do not repeat a full read or infer that a matching window resolves the semantic question. Distinguish quoted original evidence from generated summaries."));
                        continue;
                    }
                }
                let requirements = serde_json::json!({"semantic_review":review.as_ref().map(|review|
                    crate::knowledge::answer_check::repair_requirements(review,&receipts)).transpose()?,
                    "source_link_check":link_requirements.as_ref().and_then(|value|
                        serde_json::from_str::<serde_json::Value>(value).ok())}).to_string();
                if !evidence_repair_used && _round + 1 < max_rounds {
                    evidence_repair_used = true;
                    context.push(assistant_continuation(reply));
                    context.push(ContextMessage::new("system", format!(
                        "Revise the draft using the actual source receipts and these review issues. Delete every statement listed in delete_unsupported_statements entirely; do not paraphrase it, soften it, or replace it with a broader claim. Answer the original request, preserve conditions and source-specific scope, and remove unsupported claims. Include a short source-specific conditions section: name the concrete source beside every unique restriction, with its supplied wiki_citation or current external link. Never write only 'some source' or turn a restriction into a benefit. Shared equivalent constraints can be stated once. Do not call a source's case evidence a verified universal strategy or complete original reading. Remove every unsupported causal tail, efficacy claim or universal/platform-rule wording from the body. Prefer a concise bounded tutorial over broad advice. Keep source titles adjacent to individual-case restrictions. Do not expand the supplied material with common knowledge. Return the repaired answer now. Review: {requirements}")));
                    let mut focused = context
                        .iter()
                        .take_while(|message| message.role != "user")
                        .filter(|message| message.role == "system")
                        .cloned()
                        .collect::<Vec<_>>();
                    focused.push(ContextMessage::new("user", original_question.clone()));
                    for receipt in &receipts {
                        focused.push(ContextMessage::new(
                            "system",
                            store.render_execution_instruction(
                                "tool_result",
                                &[
                                    ("name", "synthesize_knowledge".into()),
                                    ("result", receipt.clone()),
                                ],
                            )?,
                        ));
                    }
                    focused.extend(
                        context
                            .iter()
                            .rev()
                            .take(2)
                            .cloned()
                            .collect::<Vec<_>>()
                            .into_iter()
                            .rev(),
                    );
                    answer_repair_context = Some(focused);
                    continue;
                }
                let reason = if link_requirements.is_some() {
                    "unsupported_source_link"
                } else {
                    "semantic_answer_rejected_after_repair"
                };
                if let Some(task) = &mut knowledge_task {
                    task.answer_failure(store, reason)?;
                }
                context.push(assistant_continuation(reply));
                context.push(ContextMessage::new("system", serde_json::json!({
                    "knowledge_answer_validation":"rejected","reason":reason,"review":requirements
                }).to_string()));
                content.clear();
                break;
            }
        }
        content = clean;
        break;
    }

    if content.trim().is_empty() {
        content = if knowledge_query {
            let ready = results
                .iter()
                .filter(|result| result.success)
                .filter_map(|result| {
                    serde_json::from_str::<serde_json::Value>(&result.content).ok()
                })
                .filter_map(|value| value["coverage"]["pages_summarized"].as_u64())
                .max()
                .unwrap_or(0);
            let language = crate::language::runtime_ui_locale();
            if language.starts_with("en") {
                format!(
                    "This knowledge query is incomplete. Summaries for {ready} selected pages are available, but this run did not produce a verified answer. Completed summaries remain saved. The available evidence does not establish that source material is missing."
                )
            } else {
                format!(
                    "这次知识查询尚未完成：已有{ready}篇入选资料的摘要可用，但本轮没有产出通过检查的回答。已完成摘要保留，当前结果不能证明原文缺失。"
                )
            }
        } else {
            progress_fallback(
                store,
                conversation_id,
                context,
                &results,
                Some(&store.render_reply_instruction("retry_exhausted", &[])?),
            )?
        };
    }

    if let Some(task) = &mut knowledge_task {
        let candidates = results
            .iter()
            .filter(|result| result.success)
            .flat_map(|result| {
                let message =
                    ContextMessage::tool_result(result.id.clone(), result.content.clone());
                crate::knowledge::candidates_in_context(&[message])
            })
            .collect::<Vec<_>>();
        if !task.finish_answer(
            store,
            &candidates,
            &content,
            answer_review_passed && answer_materials_complete,
        )? {
            content = if crate::language::runtime_ui_locale().starts_with("en") {
                "This knowledge query is incomplete because its sources changed after the answer review. Valid page summaries remain saved.".into()
            } else {
                "这次知识查询尚未完成：答复核对后来源发生变化，需要按当前版本重新核对。有效的页摘要仍保留。".into()
            };
        }
    }

    Ok(AgentOutcome {
        content,
        prompt_tokens,
        completion_tokens,
        model,
        rounds_used,
        empty_retries: empty_retries_used,
    })
}

/// Conservative omission signal, not a semantic quality verdict. Only trigger
/// when an individual source constraint has no matching content terms in
/// the answer. Paraphrases may trigger one repair, never an unbounded loop.
fn omitted_summary_constraints(answer: &str, results: &[ToolResultMsg]) -> Option<String> {
    let answer = normalize_constraint(answer);
    let mut missing = Vec::new();
    for result in results
        .iter()
        .filter(|result| result.success && result.call_name == "synthesize_knowledge")
    {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&result.content) else {
            continue;
        };
        for page in value["knowledge_page_summaries"]
            .as_array()
            .into_iter()
            .flatten()
        {
            for field in ["conditions", "limitations", "disagreements"] {
                let items = page["summary"][field]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|item| item.as_str())
                    .collect::<Vec<_>>();
                if items.is_empty() {
                    continue;
                }
                let omitted = items
                    .into_iter()
                    .filter(|item| {
                        let normalized = normalize_constraint(item);
                        let terms = crate::knowledge::select::query_terms(&normalized)
                            .into_iter()
                            .filter(|term| term.chars().count() >= 2)
                            .collect::<Vec<_>>();
                        !terms.is_empty()
                            && terms
                                .iter()
                                .filter(|term| answer.contains(term.as_str()))
                                .count()
                                * 2
                                < terms.len()
                    })
                    .collect::<Vec<_>>();
                if !omitted.is_empty() {
                    missing.push(serde_json::json!({"page_slug":page["page_slug"],"field":field,"items":omitted,
                        "source_title":page["source_title"],"source_references":page["source_references"]}));
                }
            }
        }
    }
    (!missing.is_empty())
        .then(|| serde_json::json!({"omitted_constraint_groups":missing}).to_string())
}

pub(crate) fn knowledge_query_intent(question: &str) -> bool {
    is_knowledge_query(
        &question.to_lowercase(),
        requested_knowledge_reading_mode(question),
    )
}

pub(crate) fn requested_knowledge_reading_mode(question: &str) -> &'static str {
    let lower = question.to_lowercase();
    if [
        "不要通读",
        "不用通读",
        "不需要通读",
        "不用读全文",
        "不要读全文",
        "无需全文",
        "don't read",
        "do not read",
    ]
    .iter()
    .any(|phrase| lower.contains(phrase))
    {
        return "summary";
    }
    if [
        "通读全文",
        "阅读全文",
        "读完全文",
        "完整通读",
        "read the full",
        "read every page in full",
    ]
    .iter()
    .any(|phrase| lower.contains(phrase))
    {
        "full"
    } else {
        "summary"
    }
}

fn is_knowledge_query(lower: &str, reading_mode: &str) -> bool {
    let save_destination = [
        "存进知识库",
        "存入知识库",
        "保存到知识库",
        "写入知识库",
        "加入知识库",
        "save to the knowledge base",
        "save in the knowledge base",
        "save to wiki",
    ]
    .iter()
    .any(|term| lower.contains(term));
    let explicit_read = [
        "从知识库",
        "知识库中",
        "知识库里",
        "看看",
        "查看",
        "查找",
        "检索",
        "找找",
        "总结知识库",
        "比较知识库",
        "总结知识页",
        "已有知识",
        "from the knowledge base",
        "in my knowledge base",
        "search",
        "read",
        "summarize",
    ]
    .iter()
    .any(|term| lower.contains(term));
    ["知识库", "知识页", "knowledge base", "wiki"]
        .iter()
        .any(|term| lower.contains(term))
        && (!save_destination || explicit_read || reading_mode == "full")
        && ([
            "总结",
            "比较",
            "对比",
            "解释",
            "方法",
            "整理",
            "规范",
            "教程",
            "summari",
            "compare",
            "explain",
            "tutorial",
            "guideline",
        ]
        .iter()
        .any(|term| lower.contains(term))
            || reading_mode == "full")
}

fn unsupported_source_link(answer: &str, allowed: &std::collections::HashSet<&str>) -> bool {
    answer
        .split(|ch: char| {
            ch.is_whitespace()
                || matches!(ch, '(' | ')' | '[' | ']' | '<' | '>' | '，' | '。' | '；')
        })
        .filter(|word| word.starts_with("https://") || word.starts_with("http://"))
        .any(|url| {
            !allowed.contains(url) && !allowed.contains(url.trim_end_matches(['.', ',', ';']))
        })
}

fn normalize_constraint(text: &str) -> String {
    let mut text = text.to_lowercase();
    for (from, to) in [
        ("禁止使用", "禁止"),
        ("不得使用", "禁止"),
        ("不允许", "禁止"),
        ("不得", "禁止"),
        ("七天", "7天"),
        ("七日", "7天"),
        ("7日", "7天"),
    ] {
        text = text.replace(from, to);
    }
    text
}

#[cfg(test)]
mod summary_constraint_tests {
    use super::*;
    #[test]
    fn full_read_requires_explicit_positive_request() {
        assert_eq!(
            requested_knowledge_reading_mode("通读全文后总结知识库资料"),
            "full"
        );
        assert_eq!(
            requested_knowledge_reading_mode("Read every page in full in my knowledge base"),
            "full"
        );
        assert_eq!(
            requested_knowledge_reading_mode("不要通读全文，只总结知识库摘要"),
            "summary"
        );
        assert_eq!(
            requested_knowledge_reading_mode("全文摘要已经有了，总结知识库方法"),
            "summary"
        );
        assert_eq!(
            requested_knowledge_reading_mode("核对知识页一条具体限制"),
            "summary"
        );
        assert!(!is_knowledge_query("整理视频方案并存进知识库", "summary"));
        assert!(is_knowledge_query(
            "从知识库整理运营教程，保存到知识库",
            "summary"
        ));
        assert!(is_knowledge_query("总结知识库运营方法", "summary"));
        assert!(is_knowledge_query("对比知识库里两个作者的做法", "summary"));
        assert!(is_knowledge_query(
            "解释知识库中这个概念的适用条件",
            "summary"
        ));
        assert!(!is_knowledge_query("解释这个概念", "summary"));
    }
    #[test]
    fn external_citations_must_match_current_locators_without_splitting_url_commas() {
        let allowed = std::collections::HashSet::from([
            "https://example.com/current",
            "https://example.com/a,b?q=1",
        ]);
        assert!(!unsupported_source_link(
            "[资料](https://example.com/current)",
            &allowed
        ));
        assert!(!unsupported_source_link(
            "<https://example.com/current>。",
            &allowed
        ));
        assert!(!unsupported_source_link(
            "https://example.com/current.",
            &allowed
        ));
        assert!(!unsupported_source_link(
            "[资料](https://example.com/a,b?q=1)",
            &allowed
        ));
        assert!(unsupported_source_link(
            "[旧资料](https://example.com/old)",
            &allowed
        ));
        assert!(unsupported_source_link(
            "https://example.com/current?changed=1",
            &allowed
        ));
    }
    #[test]
    fn omission_signal_uses_real_receipts_and_keeps_partial_quality_distinct() {
        let receipt = ToolResultMsg { exchange_id: None, id: "receipt".into(), call_name: "synthesize_knowledge".into(), success: true, error_kind: None,
            content: serde_json::json!({"knowledge_page_summaries":[{"page_slug":"source/example","summary":{
                "conditions":["连续记录7天数据"],"limitations":["禁止刷粉"],"disagreements":[]}}]}).to_string() };
        assert!(omitted_summary_constraints("合作推广和热门标签", &[receipt.clone()]).is_some());
        assert!(
            omitted_summary_constraints("连续记录7天数据，禁止刷粉", &[receipt.clone()]).is_none()
        );
        let mut unique = receipt.clone();
        let mut payload: serde_json::Value = serde_json::from_str(&unique.content).unwrap();
        payload["knowledge_page_summaries"][0]["summary"]["limitations"] =
            serde_json::json!(["禁止刷粉", "仅限周末发布"]);
        unique.content = payload.to_string();
        let missing =
            omitted_summary_constraints("连续记录7天数据，禁止刷粉，发布内容", &[unique]).unwrap();
        assert!(missing.contains("仅限周末发布"));
        let mut failed = receipt;
        failed.success = false;
        assert!(omitted_summary_constraints("无资料", &[failed]).is_none());
    }

    #[test]
    fn equivalent_prohibition_and_day_count_do_not_trigger_lexical_repair() {
        let receipt = ToolResultMsg { exchange_id: None, id: "synonyms".into(), call_name: "synthesize_knowledge".into(), success: true, error_kind: None,
            content: serde_json::json!({"knowledge_page_summaries":[{"page_slug":"source/test","summary":{
                "conditions":["连续记录7天数据"],"limitations":["不得刷粉"],"disagreements":[]}}]}).to_string() };
        assert!(
            omitted_summary_constraints("连续记录七天数据，禁止使用刷粉手段。", &[receipt.clone()])
                .is_none()
        );
        assert!(omitted_summary_constraints("连续记录七天数据，允许刷粉。", &[receipt]).is_some());
    }
}
