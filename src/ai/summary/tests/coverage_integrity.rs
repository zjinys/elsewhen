use super::super::*;
use super::add_history;
use super::context;
use super::fixture;
use super::good_reply;
use super::*;

#[test]
fn summary_merges_respect_child_capacity_and_preserve_every_span() {
    struct PairProvider(FakeProvider);
    impl AiProvider for PairProvider {
        fn fits_request(&self, messages: &[ContextMessage]) -> Result<bool> {
            Ok(messages.iter().all(|message| {
                serde_json::from_str::<serde_json::Value>(&message.content)
                    .ok()
                    .and_then(|value| value["parts"].as_array().map(Vec::len))
                    .is_none_or(|count| count <= 2)
            }))
        }
        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            tools: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> Result<AiReply> {
            ensure!(self.fits_request(&messages)?, "oversized merge dispatched");
            self.0.generate_reply_with_tools(messages, tools)
        }
    }
    let (_temp, store, conversation) = fixture();
    for index in 0..12 {
        store
            .send_message(
                &conversation,
                if index % 2 == 0 { "user" } else { "assistant" },
                &format!("第{index}条{}", "完整原文".repeat(350)),
                None,
            )
            .unwrap();
    }
    let provider = PairProvider(FakeProvider::new(good_reply()));
    let history = store.list_messages(&conversation).unwrap();
    let mut builder = Builder {
        store: &store,
        conversation: &conversation,
        provider: &provider,
        provider_name: "fixture",
        provider_basis: "fixture",
        model: "fixture",
        started: Instant::now(),
        requests: 0,
        cache_hits: 0,
    };
    let root = builder.build(&history).unwrap();
    store
        .validate_history_spans(&conversation, &root.spans)
        .unwrap();
    for message in history {
        assert_eq!(
            root.spans
                .iter()
                .filter(|span| span.message_id == message.id)
                .map(|span| span.end_char - span.start_char)
                .sum::<usize>(),
            message.content.chars().count()
        );
    }
    assert!(provider.0.requests.get() > 6);
}

#[test]
fn revoked_checkpoint_rebuilds_same_boundary_as_explicit_gap_without_paid_calls() {
    let (_temp, store, conversation) = fixture();
    let answer = store
        .send_message(&conversation, "assistant", "旧来源结论不能复活", None)
        .unwrap();
    store
        .send_message(&conversation, "user", "继续", None)
        .unwrap();
    store
        .upsert_wiki_page(
            &crate::storage::WikiPageDraft {
                slug: "source/gap".into(),
                kind: "source".into(),
                title: "source".into(),
                summary: String::new(),
                content_md: "来源依据".into(),
                tags: vec![],
                source_event_ids: vec![],
                status: "active".into(),
                reason: "test".into(),
                source_url: Some("https://example.com/source".into()),
            },
            crate::storage::ContentPolicy::Always,
        )
        .unwrap();
    let page = store.get_wiki_page("source/gap").unwrap().unwrap();
    let citation =
        crate::knowledge::select::citation_for_page_explicit(&store, &page, "test".into(), 100)
            .unwrap()
            .unwrap();
    let dependencies = store.capture_context_evidence(&[citation]).unwrap();
    let transaction = store.begin_write_transaction().unwrap();
    store
        .bind_context_evidence("message", &answer, &dependencies)
        .unwrap();
    transaction.unwrap().commit().unwrap();
    let provider = FakeProvider::new(good_reply());
    let mut original_builder = Builder {
        store: &store,
        conversation: &conversation,
        provider: &provider,
        provider_name: "fixture",
        provider_basis: "fixture",
        model: "fixture",
        started: Instant::now(),
        requests: 0,
        cache_hits: 0,
    };
    let original = original_builder
        .build(&store.list_messages(&conversation).unwrap()[..1])
        .unwrap();
    let id = store
        .create_page_mark(&conversation, &answer, &original.id, "auto")
        .unwrap();
    let mark = store.page_mark_by_id(&id).unwrap().unwrap();
    store
        .connection
        .execute(
            "UPDATE wiki_pages SET opinion='reject' WHERE id=?1",
            [&page.id],
        )
        .unwrap();
    let history = store.list_messages(&conversation).unwrap();
    let mut builder = Builder {
        store: &store,
        conversation: &conversation,
        provider: &provider,
        provider_name: "fixture",
        provider_basis: "fixture",
        model: "fixture",
        started: Instant::now(),
        requests: 0,
        cache_hits: 0,
    };
    let rebuilt = builder.build(&history[..1]).unwrap();
    assert_eq!(builder.requests, 0);
    assert!(
        rebuilt
            .spans
            .iter()
            .all(|span| span.gap.as_deref() == Some("evidence_unavailable"))
    );
    store
        .install_page_checkpoint(&conversation, &answer, &rebuilt.id, Some(&mark))
        .unwrap();
    let reopened = Store::open(&store.path).unwrap();
    let current = reopened.active_page_mark(&conversation).unwrap().unwrap();
    assert_eq!(current.id, id);
    assert_eq!(current.revision, mark.revision + 1);
    let messages =
        crate::ai::memory::prepare_uncompressed_context(&conversation, &reopened).unwrap();
    assert!(
        messages
            .iter()
            .any(|message| message.content.contains("覆盖缺口"))
    );
    assert!(
        !messages
            .iter()
            .any(|message| message.content.contains("旧来源结论不能复活"))
    );
    assert_eq!(
        reopened.message_content(&answer).unwrap().as_deref(),
        Some("旧来源结论不能复活")
    );
    struct InspectEvidence;
    impl AiProvider for InspectEvidence {
        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            _: Option<&[ToolSpec]>,
        ) -> Result<AiReply> {
            let payload = &messages[1].content;
            assert!(!payload.contains("旧来源结论不能复活"));
            assert!(payload.contains("evidence_unavailable"));
            assert!(payload.contains("继续"));
            Ok(good_reply())
        }
    }
    builder.provider = &InspectEvidence;
    let mixed = builder.build(&history).unwrap();
    assert_eq!(builder.requests, 1);
    assert!(mixed.spans.iter().any(|span| span.gap.is_some()));
    assert!(mixed.spans.iter().any(|span| span.gap.is_none()));
    store
        .summary_node_by_id(&conversation, &mixed.id)
        .unwrap()
        .unwrap();
}

#[test]
fn tool_prefix_checkpoint_restores_pairs_without_reexecution() {
    check_tool_prefix_checkpoint(false);
}

#[test]
fn text_tool_prefix_checkpoint_restores_pairs_without_reexecution() {
    check_tool_prefix_checkpoint(true);
}

fn check_tool_prefix_checkpoint(text_protocol: bool) {
    struct BudgetedSummary(FakeProvider);
    impl AiProvider for BudgetedSummary {
        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            tools: Option<&[ToolSpec]>,
        ) -> Result<AiReply> {
            self.0.generate_reply_with_tools(messages, tools)
        }
        fn request_budget_report(
            &self,
            messages: &[ContextMessage],
            tools: Option<&[ToolSpec]>,
        ) -> Result<Option<crate::ai::budget::BudgetReport>> {
            crate::ai::provider::OpenAiCompatibleProvider::new(
                crate::ai::provider::OpenAiCompatibleConfig {
                    model: "fixture".into(),
                    context_window: Some(32768),
                    max_tokens: Some(1024),
                    ..Default::default()
                },
            )?
            .request_budget_report(messages, tools)
        }
    }
    let (_temp, mut store, conversation) = fixture();
    let input = store
        .send_message(&conversation, "user", "汇总三个查询结果", None)
        .unwrap();
    let run = store
        .create_chat_run(&conversation, &input, "exchange-checkpoint", "worker")
        .unwrap();
    store.chat_run_identity = Some(crate::ai::generation::RunIdentity {
        id: run.id.clone(),
        owner: "worker".into(),
        started_at: Instant::now(),
    });
    let mut messages = context(&store, &conversation);
    store
        .upsert_wiki_page(
            &crate::storage::WikiPageDraft {
                slug: "source/tool-checkpoint".into(),
                kind: "source".into(),
                title: "source".into(),
                summary: String::new(),
                content_md: "可撤回的工具来源".into(),
                tags: vec![],
                source_event_ids: vec![],
                status: "active".into(),
                reason: "test".into(),
                source_url: Some("https://example.com/source".into()),
            },
            crate::storage::ContentPolicy::Always,
        )
        .unwrap();
    let page = store
        .get_wiki_page("source/tool-checkpoint")
        .unwrap()
        .unwrap();
    let citation =
        crate::knowledge::select::citation_for_page_explicit(&store, &page, "test".into(), 100)
            .unwrap()
            .unwrap();
    let dependencies = store.capture_context_evidence(&[citation]).unwrap();
    for index in 0..3 {
        let call = crate::ai::tool::ToolCall {
            id: format!("call-{index}"),
            name: "get_wiki_page".into(),
            arguments: json!({"slug":"test"}),
            raw_arguments: Some("{\"slug\":\"test\"}".into()),
        };
        let exchange = store.begin_tool_exchange(&conversation, &call).unwrap();
        let result = crate::ai::tool::ToolResultMsg::ok(&call, "已确认的历史资料。".repeat(1000));
        store.finish_tool_exchange(&exchange, &result).unwrap();
        let transaction = store.begin_write_transaction().unwrap();
        store
            .bind_context_evidence("exchange", &exchange, &dependencies)
            .unwrap();
        transaction.unwrap().commit().unwrap();
        let mut message = if text_protocol {
            messages.push(ContextMessage::new(
                "assistant",
                format!(
                    "[工具调用]{}",
                    json!({"name":call.name,"arguments":call.arguments})
                ),
            ));
            ContextMessage::new("system", result.content)
        } else {
            messages.push(ContextMessage::assistant_with_tool_calls(
                String::new(),
                vec![call.clone()],
                None,
            ));
            ContextMessage::tool_result(call.id, result.content)
        };
        message.exchange_id = Some(exchange);
        messages.push(message);
    }
    let provider = BudgetedSummary(FakeProvider::new(good_reply()));
    super::super::tool_prefix::compact(
        &store,
        &conversation,
        &provider,
        "fixture",
        &mut messages,
        None,
        "fixture",
    )
    .unwrap();
    assert!(store.tool_checkpoint(&run.id).unwrap().is_some());
    let original_checkpoint = store.tool_checkpoint(&run.id).unwrap().unwrap();
    {
        let transaction = store.begin_write_transaction().unwrap().unwrap();
        store
            .install_tool_checkpoint(
                &conversation,
                &run.id,
                &original_checkpoint.0,
                Some(&original_checkpoint),
            )
            .unwrap();
        drop(transaction);
    }
    assert_eq!(
        Store::open(&store.path)
            .unwrap()
            .tool_checkpoint(&run.id)
            .unwrap()
            .as_ref(),
        Some(&original_checkpoint)
    );
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.exchange_id.is_some())
            .count(),
        1
    );
    crate::ai::budget::validate_context_exchanges(&messages).unwrap();
    let mut restored = context(&store, &conversation);
    super::super::tool_prefix::restore(&store, &conversation, &mut restored, &provider, "fixture")
        .unwrap();
    assert_eq!(
        restored
            .iter()
            .filter(|message| message.exchange_id.is_some())
            .count(),
        1
    );
    assert!(
        restored
            .iter()
            .any(|message| message.segment.purpose == SegmentPurpose::Summary)
    );
    let count = restored.len();
    super::super::tool_prefix::restore(&store, &conversation, &mut restored, &provider, "fixture")
        .unwrap();
    assert_eq!(restored.len(), count);
    let exchanges: i64 = store
        .connection
        .query_row("SELECT COUNT(*) FROM chat_tool_exchanges", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(exchanges, 3);
    let previous = store.tool_checkpoint(&run.id).unwrap().unwrap();
    let requests = provider.0.requests.get();
    store
        .connection
        .execute(
            "UPDATE wiki_pages SET opinion='reject' WHERE id=?1",
            [&page.id],
        )
        .unwrap();
    let mut restored = context(&store, &conversation);
    super::super::tool_prefix::restore(&store, &conversation, &mut restored, &provider, "fixture")
        .unwrap();
    let checkpoint = store.tool_checkpoint(&run.id).unwrap().unwrap();
    assert_eq!(checkpoint.1, previous.1 + 1);
    assert_eq!(provider.0.requests.get(), requests);
    let rebuilt = store
        .summary_node_by_id(&conversation, &checkpoint.0)
        .unwrap()
        .unwrap();
    assert!(
        rebuilt
            .spans
            .iter()
            .all(|span| span.gap.as_deref() == Some("evidence_unavailable"))
    );
    assert!(
        restored
            .iter()
            .any(|message| message.content.contains("覆盖缺口"))
    );
    assert!(
        !restored
            .iter()
            .any(|message| message.content.contains("已确认的历史资料"))
    );
    crate::ai::budget::validate_context_exchanges(&restored).unwrap();
    let count = restored.len();
    super::super::tool_prefix::restore(&store, &conversation, &mut restored, &provider, "fixture")
        .unwrap();
    assert_eq!(restored.len(), count);
    let exchanges: i64 = store
        .connection
        .query_row("SELECT COUNT(*) FROM chat_tool_exchanges", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(exchanges, 3);
}

#[test]
fn unicode_chunks_cover_the_whole_message_including_the_tail() {
    let (_temp, store, conversation) = fixture();
    let text = format!("{}末尾的关键约束", "🦀测".repeat(5000));
    store
        .send_message(&conversation, "user", &text, None)
        .unwrap();
    let messages = store.list_messages(&conversation).unwrap();
    let parts = split_history(&messages).unwrap();
    assert_eq!(
        parts
            .iter()
            .map(|part| part.text.as_str())
            .collect::<String>(),
        text
    );
    assert!(parts.last().unwrap().text.ends_with("末尾的关键约束"));
    assert!(
        parts
            .iter()
            .all(|part| part.text.chars().count() <= CHUNK_CHARS)
    );
    store
        .validate_history_spans(
            &conversation,
            &parts
                .iter()
                .map(|part| part.span.clone())
                .collect::<Vec<_>>(),
        )
        .unwrap();
}

#[test]
fn invalid_and_truncated_results_do_not_create_summary_nodes() {
    let (_temp, store, conversation) = fixture();
    add_history(&store, &conversation);
    for reply in [
        AiReply::text("not JSON"),
        AiReply {
            finish_reason: Some("length".into()),
            ..good_reply()
        },
    ] {
        let provider = FakeProvider::new(reply);
        let mut messages = context(&store, &conversation);
        apply_summary(
            &store,
            &conversation,
            &provider,
            "fixture",
            "config",
            "gpt-4o",
            1800,
            &mut messages,
        )
        .unwrap();
        assert!(
            !messages
                .iter()
                .any(|message| message.segment.purpose == SegmentPurpose::Summary)
        );
        assert!(
            messages
                .iter()
                .any(|message| message.content.contains("摘要尚未完成或已失效"))
        );
    }
    let count: i64 = store
        .connection
        .query_row("SELECT COUNT(*) FROM chat_summary_nodes", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn summary_auxiliary_stream_never_creates_answer_deltas() {
    let (_temp, store, conversation) = fixture();
    let input = add_history(&store, &conversation);
    let run = store
        .create_chat_run(&conversation, &input, "summary-observer", "worker")
        .unwrap();
    let mut snapshot = store.snapshot_for_input(&conversation, &input).unwrap();
    snapshot.chat_run_identity = Some(crate::ai::generation::RunIdentity {
        id: run.id.clone(),
        owner: "worker".into(),
        started_at: std::time::Instant::now(),
    });
    let mut messages = context(&snapshot, &conversation);
    let provider = FakeProvider::new(good_reply());
    apply_summary(
        &snapshot,
        &conversation,
        &provider,
        "fixture",
        "config",
        "gpt-4o",
        1800,
        &mut messages,
    )
    .unwrap();
    assert!(
        messages
            .iter()
            .any(|message| message.segment.purpose == SegmentPurpose::Summary)
    );
    let events = store.chat_run_events(&run.id, 0, 256).unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event.kind.as_str(), "draft_reset" | "text_delta"))
    );
    assert!(store.chat_run(&run.id).unwrap().unwrap().content.is_empty());
}

#[test]
fn incomplete_bounded_work_keeps_leaf_cache_without_claiming_full_coverage() {
    let (_temp, store, conversation) = fixture();
    for _ in 0..8 {
        store
            .send_message(&conversation, "user", &"historical ".repeat(3000), None)
            .unwrap();
    }
    let provider = FakeProvider::new(good_reply());
    let history = store.list_messages(&conversation).unwrap();
    let mut builder = Builder {
        store: &store,
        conversation: &conversation,
        provider: &provider,
        provider_name: "fixture",
        provider_basis: "config",
        model: "gpt-4o",
        requests: MAX_REQUESTS - 1,
        cache_hits: 0,
        started: Instant::now(),
    };
    assert!(builder.build(&history).is_err());
    assert_eq!(provider.requests.get(), 1);
    assert!(store.active_page_mark(&conversation).unwrap().is_none());
    builder.requests = 0;
    let root = builder.build(&history).unwrap();
    assert_eq!(builder.cache_hits, 1);
    assert_eq!(
        root.spans.last().unwrap().message_id,
        history.last().unwrap().id
    );
}
