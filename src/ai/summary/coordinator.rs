use super::*;
use crate::ai::tool::ToolSpec;

pub(crate) fn prepare(
    store: &Store,
    conversation: &str,
    provider: &dyn AiProvider,
    provider_name: &str,
    context: &mut Vec<ContextMessage>,
    tools: Option<&[ToolSpec]>,
    result_reserve: usize,
) -> Result<()> {
    let _scope = super::super::generation::ExecutionScope::enter(store);
    let settings = store.context_budget_settings()?;
    fit_optional_background(
        provider,
        context,
        tools,
        settings.trigger_percent.unwrap_or(90) as usize,
        result_reserve,
    )?;
    if result_reserve == 0 {
        fit_current_input(
            store,
            conversation,
            provider,
            provider_name,
            context,
            tools,
            result_reserve,
        )?;
    }
    let Some(report) = provider.request_budget_report(context, tools)? else {
        return Ok(());
    };
    let limit = report.input_limit.context("渠道输出预留无法容纳")?;
    if let Some(mark) = store.active_page_mark(conversation)? {
        if mark.override_json.is_none()
            && store
                .summary_node_by_id(conversation, &mark.summary_node_id)
                .is_err()
        {
            let key = content_hash(
                &json!([
                    "rebuild",
                    mark.id,
                    mark.revision,
                    report.model,
                    report.window,
                    report.output_reserve,
                    store
                        .list_messages(conversation)?
                        .iter()
                        .map(message_basis)
                        .collect::<Vec<_>>()
                ])
                .to_string(),
            );
            let now = chrono::Utc::now().to_rfc3339();
            let owner = uuid::Uuid::new_v4().to_string();
            let acquired = store.connection.execute("INSERT INTO chat_compaction_attempts(basis,conversation_id,status,retry_after,updated_at,owner) VALUES(?1,?2,'running',?3,?4,?5) ON CONFLICT(basis) DO UPDATE SET status='running',retry_after=excluded.retry_after,updated_at=excluded.updated_at,owner=excluded.owner WHERE chat_compaction_attempts.retry_after<=?4", rusqlite::params![key,conversation,(chrono::Utc::now()+chrono::Duration::minutes(15)).to_rfc3339(),now,owner])?;
            if acquired == 1 {
                let result = rebuild(store, conversation, provider, provider_name, context, &mark);
                store.connection.execute(
                    "UPDATE chat_compaction_attempts SET status=?2 WHERE basis=?1 AND owner=?3 AND status='running'",
                    rusqlite::params![
                        key,
                        if result.is_ok() {
                            "completed"
                        } else {
                            "failed"
                        },
                        owner
                    ],
                )?;
                super::super::generation::check(store)?;
            }
        }
    }
    let report = provider
        .request_budget_report(context, tools)?
        .context("重建后预算缺失")?;
    let trigger = (report.window * settings.trigger_percent.unwrap_or(90) as usize / 100)
        .min(limit.saturating_sub(result_reserve));
    if report.input_tokens_before <= trigger {
        return Ok(());
    }
    let started = Instant::now();
    let growth = growth_reserve(context, &report.model, report.output_reserve);
    let target_input = trigger.saturating_sub(growth);
    let mark = store.active_page_mark(conversation)?.filter(|mark| {
        store
            .summary_node_by_id(conversation, &mark.summary_node_id)
            .is_ok_and(|node| node.is_some())
    });
    let history = store.list_messages(conversation)?;
    let latest_user = history
        .iter()
        .rfind(|message| message.role == "user")
        .map(|message| content_hash(&message.id));
    let increment_tokens: usize = context
        .iter()
        .filter(|message| {
            message.segment.purpose == SegmentPurpose::History
                && message.segment.identity_hash != latest_user
        })
        .map(|message| super::super::budget::text_tokens(&report.model, &message.content) + 8)
        .sum();
    let covered_end = mark
        .as_ref()
        .and_then(|mark| {
            history
                .iter()
                .position(|message| message.id == mark.boundary_message_id)
        })
        .map_or(0, |position| position + 1);
    let attempt_history: Vec<_> = if increment_tokens >= 512 {
        history[covered_end..]
            .iter()
            .take(history.len().saturating_sub(covered_end + 1))
            .map(message_basis)
            .collect()
    } else {
        Vec::new()
    };
    let prefix = history
        .iter()
        .take_while(|message| {
            context.iter().any(|entry| {
                entry.segment.identity_hash.as_deref() == Some(content_hash(&message.id).as_str())
            })
        })
        .count();
    let exchange_ids: Vec<_> = context
        .iter()
        .filter_map(|message| message.exchange_id.as_deref())
        .collect();
    if mark.is_none() && prefix < 2 && exchange_ids.len() < 2 {
        return Ok(());
    }
    let basis = content_hash(&json!({
        "mark":mark.as_ref().map(|mark| (&mark.id,mark.revision)),
        "history":attempt_history,
        "limit":target_input,"model":report.model,"output":report.output_reserve,
        "provider":provider_name,
        "exchanges":exchange_ids,
        "history_target":settings.history_target,
        "strategy":store.prompt_dependency(&["summary.policy","summary.fixed_contract","task.processing.fixed_contract"])?
    }).to_string());
    let blocked: bool = store.connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM chat_compaction_attempts WHERE basis=?1 AND (status IN ('completed','no_gain') OR retry_after> ?2))",
        rusqlite::params![basis,chrono::Utc::now().to_rfc3339()], |row| row.get(0),
    )?;
    if blocked {
        return Ok(());
    }
    let retry_after = (chrono::Utc::now() + chrono::Duration::minutes(15)).to_rfc3339();
    let owner = uuid::Uuid::new_v4().to_string();
    let acquired = store.connection.execute(
        "INSERT INTO chat_compaction_attempts(basis,conversation_id,status,retry_after,updated_at,owner) VALUES(?1,?2,'running',?3,?4,?5) ON CONFLICT(basis) DO UPDATE SET status='running',retry_after=excluded.retry_after,updated_at=excluded.updated_at,owner=excluded.owner WHERE chat_compaction_attempts.status NOT IN ('completed','no_gain') AND chat_compaction_attempts.retry_after<=?4",
        rusqlite::params![basis,conversation,retry_after,chrono::Utc::now().to_rfc3339(),owner],
    )?;
    if acquired == 0 {
        return Ok(());
    }
    let result = (|| -> Result<()> {
        super::tool_prefix::compact(
            store,
            conversation,
            provider,
            provider_name,
            context,
            tools,
            &report.model,
        )?;
        let baseline = provider
            .request_budget_report(context, tools)?
            .context("整理预算缺失")?;
        if baseline.input_tokens_before <= target_input {
            return Ok(());
        }
        if let Some(mark) = &mark {
            if mark.override_json.is_none() && increment_tokens < 512 {
                let previous = store
                    .summary_node_by_id(conversation, &mark.summary_node_id)?
                    .context("压缩摘要已失效")?;
                let identity = content_hash(&previous.id);
                if let Some(position) = context
                    .iter()
                    .position(|message| message.segment.identity_hash.as_deref() == Some(&identity))
                {
                    let mut builder = Builder {
                        store,
                        conversation,
                        provider,
                        provider_name,
                        provider_basis: provider_name,
                        model: &report.model,
                        started: Instant::now(),
                        requests: 0,
                        cache_hits: 0,
                    };
                    let original_tokens = super::super::budget::text_tokens(
                        &report.model,
                        &json!([previous.body, previous.protected]).to_string(),
                    );
                    let candidate = builder.merge(&[previous], true)?;
                    let candidate_tokens = super::super::budget::text_tokens(
                        &report.model,
                        &json!([candidate.body, candidate.protected]).to_string(),
                    );
                    let replacement = checkpoint_context(store, &candidate)?;
                    let mut proposed = context.clone();
                    proposed[position] = replacement;
                    let after = provider
                        .request_budget_report(&proposed, tools)?
                        .context("摘要渠道预算缺失")?;
                    if candidate_tokens < original_tokens
                        && after.input_tokens_before < baseline.input_tokens_before
                    {
                        store.install_page_checkpoint(
                            conversation,
                            &mark.boundary_message_id,
                            &candidate.id,
                            Some(mark),
                        )?;
                        *context = proposed;
                        super::metrics::record(
                            store,
                            conversation,
                            "capacity_refit",
                            &baseline,
                            &after,
                            started.elapsed(),
                        )?;
                    }
                }
            }
        }
        let fixed: Vec<_> = context
            .iter()
            .filter(|message| {
                !matches!(
                    message.segment.purpose,
                    SegmentPurpose::History | SegmentPurpose::Summary
                )
            })
            .cloned()
            .collect();
        let fixed_tokens = provider
            .request_budget_report(&fixed, tools)?
            .context("固定上下文预算缺失")?
            .input_tokens_before;
        let available_history = target_input.saturating_sub(fixed_tokens);
        let target = settings.history_target.map_or(available_history, |target| {
            available_history.min(target as usize)
        });
        let progress = apply_summary(
            store,
            conversation,
            provider,
            provider_name,
            provider_name,
            &report.model,
            target.max(1),
            context,
        )?;
        ensure!(!progress.failed, "历史整理失败；保留原检查点与已完成节点");
        Ok(())
    })();
    let after = provider
        .request_budget_report(context, tools)?
        .context("整理后预算缺失")?;
    let status = if result.is_err() {
        "failed"
    } else if after.input_tokens_before < report.input_tokens_before {
        "completed"
    } else {
        "no_gain"
    };
    store.connection.execute(
        "UPDATE chat_compaction_attempts SET status=?2,updated_at=?3 WHERE basis=?1 AND owner=?4 AND status='running'",
        rusqlite::params![basis, status, chrono::Utc::now().to_rfc3339(),owner],
    )?;
    super::super::generation::event(
        store,
        "compaction_result",
        json!({"basis":basis,"status":status,"before":report.input_tokens_before,"after":after.input_tokens_before,"released_tokens":report.input_tokens_before.saturating_sub(after.input_tokens_before),"trigger":trigger,"target_input":target_input,"growth_reserve":growth,"growth_available":trigger.saturating_sub(after.input_tokens_before),"target_met":after.input_tokens_before<=target_input,"result_reserve":result_reserve,"elapsed_ms":started.elapsed().as_millis()}),
    )?;
    if result_reserve == 0 {
        fit_current_input(
            store,
            conversation,
            provider,
            provider_name,
            context,
            tools,
            0,
        )?;
    }
    super::super::generation::check(store)
}

fn growth_reserve(context: &[ContextMessage], model: &str, output: usize) -> usize {
    let completed = context.iter().rposition(|message| {
        message.role == "assistant" && message.tool_calls.as_ref().is_none_or(Vec::is_empty)
    });
    let observed = completed
        .and_then(|end| {
            context[..end]
                .iter()
                .rposition(|message| message.role == "user")
                .map(|start| {
                    context[start..=end]
                        .iter()
                        .map(|message| {
                            super::super::budget::text_tokens(model, &message.content) + 8
                        })
                        .sum::<usize>()
                })
        })
        .unwrap_or(0);
    let current = context
        .iter()
        .rfind(|message| message.role == "user")
        .map_or(0, |message| {
            super::super::budget::text_tokens(model, &message.content) + 8
        });
    observed.min(current.saturating_add(output)).max(output)
}

fn fit_current_input(
    store: &Store,
    conversation: &str,
    provider: &dyn AiProvider,
    provider_name: &str,
    context: &mut Vec<ContextMessage>,
    tools: Option<&[ToolSpec]>,
    result_reserve: usize,
) -> Result<()> {
    let Some(report) = provider.request_budget_report(context, tools)? else {
        return Ok(());
    };
    let Some(limit) = report.input_limit else {
        return Ok(());
    };
    let limit = limit.saturating_sub(result_reserve);
    if report.input_tokens_before <= limit {
        return Ok(());
    }
    let history = store.list_messages(conversation)?;
    let Some(original) = history.iter().rev().find(|message| message.role == "user") else {
        return Ok(());
    };
    let Some(position) = context.iter().rposition(|message| {
        message.role == "user"
            && message.content == original.content
            && message.segment.identity_hash.as_deref() == Some(content_hash(&original.id).as_str())
    }) else {
        return Ok(());
    };
    let mut fixed = context.clone();
    fixed.remove(position);
    let baseline = provider
        .request_budget_report(&fixed, tools)?
        .context("当前材料预算缺失")?;
    if baseline.input_tokens_before >= limit {
        return Ok(());
    }
    let current_tokens = super::super::budget::text_tokens(&report.model, &original.content);
    if current_tokens <= limit / 2 {
        return Ok(());
    }
    let mut builder = Builder {
        store,
        conversation,
        provider,
        provider_name,
        provider_basis: provider_name,
        model: &report.model,
        started: Instant::now(),
        requests: 0,
        cache_hits: 0,
    };
    let node = builder.build(std::slice::from_ref(original))?;
    let mut projection = summary_context(store, &node)?;
    projection.content = format!(
        "以下是本条用户输入的生成摘要，不是逐字原文。原文已完整保存，message_id={}，summary_id={}，字符数={}。需要原话、精确数据或全文处理时，使用 read_conversation_history 分页回读；不得把摘要当作完整原文。\n{}",
        original.id,
        node.id,
        original.content.chars().count(),
        projection.content,
    );
    projection.role = "user".into();
    projection = projection.with_segment(
        SegmentPurpose::CurrentInput,
        SegmentOrigin::Derived,
        Some(&node.id),
        OmissionPolicy::Required,
    );
    let mut proposed = context.clone();
    proposed[position] = projection;
    let after = provider
        .request_budget_report(&proposed, tools)?
        .context("材料整理后预算缺失")?;
    if after.input_tokens_before < report.input_tokens_before && after.input_tokens_before <= limit
    {
        *context = proposed;
        super::super::generation::event(
            store,
            "current_input_compacted",
            json!({"message_id":original.id,"summary_id":node.id,"before":report.input_tokens_before,"after":after.input_tokens_before,"requests":builder.requests}),
        )?;
    }
    Ok(())
}

fn fit_optional_background(
    provider: &dyn AiProvider,
    context: &mut Vec<ContextMessage>,
    tools: Option<&[ToolSpec]>,
    trigger_percent: usize,
    result_reserve: usize,
) -> Result<()> {
    let Some(report) = provider.request_budget_report(context, tools)? else {
        return Ok(());
    };
    let mut omissions = Vec::new();
    let required: HashSet<_> = context
        .iter()
        .filter(|message| !message.optional_background)
        .map(|message| message.segment.version.clone())
        .collect();
    let mut seen = required;
    context.retain(|message| {
        if !message.optional_background {
            return true;
        }
        if seen.insert(message.segment.version.clone()) {
            return true;
        }
        crate::ai::memory::note_omission(
            &mut omissions,
            &message.segment,
            &report.model,
            super::super::budget::text_tokens(&report.model, &message.content),
            "duplicate_optional_background",
        );
        false
    });
    let fixed: Vec<_> = context
        .iter()
        .filter(|message| !message.optional_background)
        .cloned()
        .collect();
    let baseline = provider
        .request_budget_report(&fixed, tools)?
        .context("固定上下文预算缺失")?;
    let ceiling = (report.window * trigger_percent / 100).min(
        report
            .input_limit
            .unwrap_or(0)
            .saturating_sub(result_reserve),
    );
    let target = ceiling.saturating_sub(baseline.input_tokens_before);
    loop {
        let total = provider
            .request_budget_report(context, tools)?
            .context("背景预算缺失")?;
        if total
            .input_tokens_before
            .saturating_sub(baseline.input_tokens_before)
            <= target
        {
            break;
        }
        let Some(index) = context
            .iter()
            .rposition(|message| message.optional_background)
        else {
            break;
        };
        let message = context.remove(index);
        crate::ai::memory::note_omission(
            &mut omissions,
            &message.segment,
            &report.model,
            super::super::budget::text_tokens(&report.model, &message.content),
            "shared_optional_background_budget",
        );
    }
    if let Some(message) = context.first_mut() {
        message.selection_omissions.extend(omissions);
    }
    Ok(())
}

pub(super) fn rebuild(
    store: &Store,
    conversation: &str,
    provider: &dyn AiProvider,
    provider_name: &str,
    context: &mut Vec<ContextMessage>,
    mark: &crate::storage::PageMark,
) -> Result<()> {
    let started = Instant::now();
    let history = store.list_messages(conversation)?;
    let Some(boundary) = history
        .iter()
        .position(|message| message.id == mark.boundary_message_id)
    else {
        return Ok(());
    };
    let Some(report) = provider.request_budget_report(context, None)? else {
        return Ok(());
    };
    let mut builder = Builder {
        store,
        conversation,
        provider,
        provider_name,
        provider_basis: provider_name,
        model: &report.model,
        started: Instant::now(),
        requests: 0,
        cache_hits: 0,
    };
    let node = builder.rebuild_prefix(mark, &history[..=boundary])?;
    let identities: HashSet<_> = history[..=boundary]
        .iter()
        .map(|message| content_hash(&message.id))
        .chain(std::iter::once(content_hash(&mark.summary_node_id)))
        .collect();
    let mut proposed: Vec<_> = context
        .iter()
        .filter(|message| {
            !message
                .segment
                .identity_hash
                .as_ref()
                .is_some_and(|identity| identities.contains(identity))
        })
        .cloned()
        .collect();
    proposed.insert(1.min(proposed.len()), checkpoint_context(store, &node)?);
    store.install_page_checkpoint(
        conversation,
        &mark.boundary_message_id,
        &node.id,
        Some(mark),
    )?;
    *context = proposed;
    if let Some(after) = provider.request_budget_report(context, None)? {
        super::metrics::record(
            store,
            conversation,
            "evidence_rebuild",
            &report,
            &after,
            started.elapsed(),
        )?;
    }
    super::super::generation::event(
        store,
        "summary_rebuilt",
        json!({"mark":mark.id,"revision":mark.revision + 1,"gaps":node.spans.iter().filter(|span| span.gap.is_some()).count(),"requests":builder.requests}),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct BudgetedSummary {
        requests: Cell<usize>,
        provider: crate::ai::provider::OpenAiCompatibleProvider,
        reply: String,
    }

    impl BudgetedSummary {
        fn new() -> Self {
            Self {
                requests: Cell::new(0),
                reply: json!({"goals":["处理材料"],"constraints":["精确内容需回读原文"],"facts":[],"decisions":[],"unfinished":[]}).to_string(),
                provider: crate::ai::provider::OpenAiCompatibleProvider::new(
                    crate::ai::provider::OpenAiCompatibleConfig {
                        model: "fixture".into(),
                        context_window: Some(4096),
                        max_tokens: Some(512),
                        ..Default::default()
                    },
                )
                .unwrap(),
            }
        }
    }

    impl AiProvider for BudgetedSummary {
        fn request_budget_report(
            &self,
            messages: &[ContextMessage],
            tools: Option<&[ToolSpec]>,
        ) -> Result<Option<crate::ai::budget::BudgetReport>> {
            self.provider.request_budget_report(messages, tools)
        }
        fn fits_request(&self, messages: &[ContextMessage]) -> Result<bool> {
            self.provider.fits_request(messages)
        }
        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            _: Option<&[ToolSpec]>,
        ) -> Result<AiReply> {
            ensure!(
                self.fits_request(&messages)?,
                "test observed oversized summary input"
            );
            self.requests.set(self.requests.get() + 1);
            Ok(AiReply::text(self.reply.clone()))
        }
    }

    #[test]
    fn optional_background_shares_headroom_without_paid_history_work_or_dropping_selected_evidence()
    {
        let (_temp, store, conversation) = super::super::tests::fixture();
        store
            .send_message(&conversation, "user", "短问题", None)
            .unwrap();
        let mut context = super::super::tests::context(&store, &conversation);
        let selected = ContextMessage::new("system", "用户选中的证据").with_segment(
            SegmentPurpose::SelectedEvidence,
            SegmentOrigin::KnowledgeSelection,
            Some("selected"),
            OmissionPolicy::Required,
        );
        context.insert(1, selected.clone());
        context.insert(
            2,
            ContextMessage::new("system", selected.content.clone()).with_segment(
                SegmentPurpose::PersonalMemory,
                SegmentOrigin::Derived,
                Some("duplicate"),
                OmissionPolicy::OptionalBackground,
            ),
        );
        context.insert(
            3,
            ContextMessage::new("system", "可选背景".repeat(3000)).with_segment(
                SegmentPurpose::PersonalProfile,
                SegmentOrigin::Derived,
                Some("profile"),
                OmissionPolicy::OptionalBackground,
            ),
        );
        let provider = BudgetedSummary::new();
        prepare(
            &store,
            &conversation,
            &provider,
            "fixture",
            &mut context,
            None,
            0,
        )
        .unwrap();
        assert_eq!(provider.requests.get(), 0);
        assert!(
            context
                .iter()
                .any(|message| message.segment == selected.segment)
        );
        assert!(!context.iter().any(|message| message.optional_background));
        assert!(
            context[0]
                .selection_omissions
                .iter()
                .any(|omission| omission.reason == "duplicate_optional_background")
        );
        assert!(
            context[0]
                .selection_omissions
                .iter()
                .any(|omission| omission.reason == "shared_optional_background_budget")
        );
    }

    #[test]
    fn oversized_current_input_uses_bounded_chunks_and_reusable_projection_without_changing_original()
     {
        let (_temp, store, conversation) = super::super::tests::fixture();
        let text = format!("{}末尾要求：保留原文。", "材料事实".repeat(1600));
        let id = store
            .send_message(&conversation, "user", &text, None)
            .unwrap();
        let provider = BudgetedSummary::new();
        let mut context = super::super::tests::context(&store, &conversation);
        prepare(
            &store,
            &conversation,
            &provider,
            "fixture",
            &mut context,
            None,
            0,
        )
        .unwrap();
        assert!(provider.requests.get() > 1);
        assert!(context.iter().any(|message| message.role == "user"
            && message.content.contains("生成摘要")
            && message.content.contains(&id)));
        assert!(provider.fits_request(&context).unwrap());
        assert_eq!(
            store.message_content(&id).unwrap().as_deref(),
            Some(text.as_str())
        );
        assert!(store.active_page_mark(&conversation).unwrap().is_none());
        let requests = provider.requests.get();
        let mut reopened = super::super::tests::context(&store, &conversation);
        prepare(
            &store,
            &conversation,
            &provider,
            "fixture",
            &mut reopened,
            None,
            0,
        )
        .unwrap();
        assert_eq!(provider.requests.get(), requests);
        let mut impossible = super::super::tests::context(&store, &conversation);
        impossible[0] = ContextMessage::new("system", "不可丢弃的固定指令".repeat(4000));
        prepare(
            &store,
            &conversation,
            &provider,
            "fixture",
            &mut impossible,
            None,
            0,
        )
        .unwrap();
        assert_eq!(provider.requests.get(), requests);
    }

    #[test]
    fn sustained_turns_leave_measured_growth_space_and_reopen_without_resummarizing() {
        let (_temp, store, conversation) = super::super::tests::fixture();
        let provider = BudgetedSummary::new();
        let mut compacted = 0;
        let mut previous_mark = None;
        for round in 0..30 {
            let question = format!("第{round}轮保留原文约束。{}", "输入细节".repeat(120));
            store
                .send_message(&conversation, "user", &question, None)
                .unwrap();
            let mut context =
                crate::ai::memory::prepare_uncompressed_context(&conversation, &store).unwrap();
            context.retain(|message| {
                matches!(
                    message.segment.purpose,
                    SegmentPurpose::History
                        | SegmentPurpose::Summary
                        | SegmentPurpose::CurrentInput
                )
            });
            context.insert(0, ContextMessage::new("system", "required rules"));
            let before = provider
                .request_budget_report(&context, None)
                .unwrap()
                .unwrap();
            let growth = growth_reserve(&context, &before.model, before.output_reserve);
            prepare(
                &store,
                &conversation,
                &provider,
                "fixture",
                &mut context,
                None,
                0,
            )
            .unwrap();
            let after = provider
                .request_budget_report(&context, None)
                .unwrap()
                .unwrap();
            assert!(
                after.input_tokens_before <= after.input_limit.unwrap(),
                "round {round}: input={} limit={:?}",
                after.input_tokens_before,
                after.input_limit
            );
            assert!(
                context
                    .iter()
                    .any(|message| message.role == "user" && message.content == question)
            );
            let mark = store.active_page_mark(&conversation).unwrap();
            let identity = mark.as_ref().map(|mark| (mark.id.clone(), mark.revision));
            if identity != previous_mark {
                compacted += 1;
                let trigger = (before.window * 90 / 100).min(before.input_limit.unwrap());
                assert!(
                    after.input_tokens_before <= trigger.saturating_sub(growth),
                    "round {round}: before={}, after={}, target={}",
                    before.input_tokens_before,
                    after.input_tokens_before,
                    trigger.saturating_sub(growth)
                );
                let requests = provider.requests.get();
                let reopened = Store::open(&store.path).unwrap();
                let mut cold =
                    crate::ai::memory::prepare_uncompressed_context(&conversation, &reopened)
                        .unwrap();
                cold.retain(|message| {
                    matches!(
                        message.segment.purpose,
                        SegmentPurpose::History
                            | SegmentPurpose::Summary
                            | SegmentPurpose::CurrentInput
                    )
                });
                cold.insert(0, ContextMessage::new("system", "required rules"));
                prepare(
                    &reopened,
                    &conversation,
                    &provider,
                    "fixture",
                    &mut cold,
                    None,
                    0,
                )
                .unwrap();
                assert_eq!(
                    provider.requests.get(),
                    requests,
                    "cold open repeated paid compaction"
                );
                previous_mark = identity;
            }
            store
                .send_message(
                    &conversation,
                    "assistant",
                    &"已检查材料，任务未全部完成。".repeat(12),
                    None,
                )
                .unwrap();
        }
        assert!(compacted > 2 && compacted < 20, "compactions={compacted}");
        assert_eq!(store.list_messages(&conversation).unwrap().len(), 60);
        let metrics: String = store.connection.query_row("SELECT metrics_json FROM chat_compaction_attempts WHERE metrics_json IS NOT NULL ORDER BY rowid DESC LIMIT 1", [], |row| row.get(0)).unwrap();
        let metrics: serde_json::Value = serde_json::from_str(&metrics).unwrap();
        assert!(metrics["released_tokens"].as_u64().unwrap() > 0);
        assert!(metrics["turns_since_previous"].as_u64().unwrap() > 0);
        assert!(metrics["elapsed_ms"].is_number());
    }

    #[test]
    fn failed_large_input_does_not_poison_a_following_short_turn() {
        let (_temp, store, conversation) = super::super::tests::fixture();
        let original = "大材料的原文".repeat(1400);
        let id = store
            .send_message(&conversation, "user", &original, None)
            .unwrap();
        let provider = BudgetedSummary::new();
        let mut impossible = super::super::tests::context(&store, &conversation);
        impossible[0] = ContextMessage::new("system", "本次必要开销".repeat(3000));
        prepare(
            &store,
            &conversation,
            &provider,
            "fixture",
            &mut impossible,
            None,
            0,
        )
        .unwrap();
        assert!(!provider.fits_request(&impossible).unwrap());
        assert_eq!(provider.requests.get(), 0);
        store
            .send_message(
                &conversation,
                "assistant",
                "本轮未完成：必要输入超出容量。",
                None,
            )
            .unwrap();
        store
            .send_message(&conversation, "user", "现在只回答短问题", None)
            .unwrap();
        let mut context = super::super::tests::context(&store, &conversation);
        prepare(
            &store,
            &conversation,
            &provider,
            "fixture",
            &mut context,
            None,
            0,
        )
        .unwrap();
        assert!(provider.fits_request(&context).unwrap());
        assert!(
            context
                .iter()
                .any(|message| message.content == "现在只回答短问题")
        );
        assert_eq!(
            store.message_content(&id).unwrap().as_deref(),
            Some(original.as_str())
        );
    }

    #[test]
    fn smaller_capacity_refits_same_boundary_once_and_keeps_coverage() {
        for gain in [true, false] {
            let (_temp, store, conversation) = super::super::tests::fixture();
            store
                .send_message(&conversation, "user", &"来源记录".repeat(500), None)
                .unwrap();
            let boundary = store
                .send_message(&conversation, "assistant", "尚待审核，未执行。", None)
                .unwrap();
            store
                .send_message(&conversation, "user", "继续核对", None)
                .unwrap();
            let mut verbose = BudgetedSummary::new();
            verbose.provider = crate::ai::provider::OpenAiCompatibleProvider::new(
                crate::ai::provider::OpenAiCompatibleConfig {
                    model: "fixture".into(),
                    context_window: Some(32768),
                    max_tokens: Some(512),
                    ..Default::default()
                },
            )
            .unwrap();
            verbose.reply = json!({"goals":["处理材料"],"constraints":["精确内容需回读原文"],"facts":["背景细节".repeat(90),"其他细节".repeat(90)],"decisions":[],"unfinished":[]}).to_string();
            let id = super::super::generate_page_mark(
                &store,
                &conversation,
                &boundary,
                &verbose,
                "fixture",
                "fixture",
                "fixture",
                "auto",
            )
            .unwrap();
            let old = store.page_mark_by_id(&id).unwrap().unwrap();
            let original = store
                .summary_node_by_id(&conversation, &old.summary_node_id)
                .unwrap()
                .unwrap();
            let mut context =
                crate::ai::memory::prepare_uncompressed_context(&conversation, &store).unwrap();
            context.retain(|message| {
                matches!(
                    message.segment.purpose,
                    SegmentPurpose::History | SegmentPurpose::Summary
                )
            });
            context.insert(0, ContextMessage::new("system", "必要约束".repeat(300)));
            let mut provider = BudgetedSummary::new();
            if !gain {
                provider.reply = verbose.reply.clone();
            }
            let before = provider
                .request_budget_report(&context, None)
                .unwrap()
                .unwrap();
            assert!(before.input_tokens_before > before.input_limit.unwrap());
            prepare(
                &store,
                &conversation,
                &provider,
                "fixture",
                &mut context,
                None,
                0,
            )
            .unwrap();
            let current = store.active_page_mark(&conversation).unwrap().unwrap();
            assert_eq!(current.id, old.id);
            assert_eq!(current.boundary_message_id, old.boundary_message_id);
            assert_eq!(current.revision, old.revision + i64::from(gain));
            assert_eq!(
                store
                    .summary_node_by_id(&conversation, &current.summary_node_id)
                    .unwrap()
                    .unwrap()
                    .spans,
                original.spans
            );
            let after = provider
                .request_budget_report(&context, None)
                .unwrap()
                .unwrap();
            if gain {
                assert!(after.input_tokens_before < before.input_tokens_before);
                assert!(after.input_tokens_before <= after.input_limit.unwrap());
            } else {
                assert_eq!(after.input_tokens_before, before.input_tokens_before);
                store
                    .send_message(&conversation, "user", "新的短问", None)
                    .unwrap();
                context =
                    crate::ai::memory::prepare_uncompressed_context(&conversation, &store).unwrap();
                context.retain(|message| {
                    matches!(
                        message.segment.purpose,
                        SegmentPurpose::History | SegmentPurpose::Summary
                    )
                });
                context.insert(0, ContextMessage::new("system", "必要约束".repeat(300)));
            }
            let requests = provider.requests.get();
            prepare(
                &store,
                &conversation,
                &provider,
                "fixture",
                &mut context,
                None,
                0,
            )
            .unwrap();
            assert_eq!(provider.requests.get(), requests);
        }
    }
}
