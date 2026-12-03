use super::super::super::*;
use super::super::continuity_tests::*;
use super::missing_call_reply;
use super::protocol_http_fixture;
use super::*;

#[test]
fn large_wiki_directory_allows_second_model_request_near_context_limit() {
    let (store, path) = temporary_database();
    for index in 0..204 {
        store
            .upsert_wiki_page(
                &crate::storage::WikiPageDraft {
                    slug: format!("source/{index:03}"),
                    kind: "source".into(),
                    title: format!("导入的小红书闲鱼资料 {index}"),
                    summary: "小红书闲鱼收入资料摘要".repeat(30),
                    content_md: format!("{index}{}", "原文保留在知识页".repeat(100)),
                    tags: vec![],
                    source_event_ids: vec![],
                    status: "active".into(),
                    reason: "fixture".into(),
                    source_url: None,
                },
                crate::storage::ContentPolicy::Always,
            )
            .unwrap();
    }
    let (url, server) = protocol_http_fixture(vec![
        (
            200,
            json!({"choices":[{"message":{"content":"","tool_calls":[{"id":"directory-call","type":"function","function":{"name":"list_wiki_pages","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}),
        ),
        (
            200,
            json!({"choices":[{"message":{"content":"目录中已看到新导入的资料，可以继续按主题阅读。"},"finish_reason":"stop"}]}),
        ),
    ]);
    let provider = OpenAiCompatibleProvider::new(crate::ai::provider::OpenAiCompatibleConfig {
        base_url: url,
        api_key: "fixture-key".into(),
        model: "deepseek-flash".into(),
        temperature: 0.7,
        max_tokens: None,
        context_window: Some(131072),
    })
    .unwrap();
    let conversation = store.create_conversation(None, None).unwrap();
    // 3.5 万字的必要上下文：按 deepseek 族现行口径（每字 1.344）约 4.7 万
    // 估算 token，与事故当时的初始预算相当。汉字系数下调前这里是 2.1 万字。
    let mut context = vec![
        ContextMessage::new("system", "必要上下文".repeat(7000)),
        ContextMessage::new("user", "保留上一轮约束"),
        ContextMessage::new("assistant", "上一轮结果仍待确认"),
        ContextMessage::new(
            "user",
            "我今天导入了几篇关于小红书、闲鱼收入的知识页，你可以去看看",
        ),
    ];
    let result = run_agent_loop(
        &provider,
        "fixture",
        &mut context,
        &ToolRegistry::deferred_runtime(),
        &store,
        &conversation,
        chrono::Utc::now(),
    )
    .unwrap();
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(result.content.contains("新导入的资料"));
    let first_tokens = crate::ai::budget::input_tokens("deepseek-flash", &requests[0]);
    assert!(
        first_tokens > 45000,
        "fixture 应接近实际失败的初始预算：{first_tokens}"
    );
    assert!(crate::ai::budget::input_tokens("deepseek-flash", &requests[1]) <= 122880);
    let messages = requests[1]["messages"].as_array().unwrap();
    let directory = messages
        .iter()
        .find(|message| message["tool_call_id"] == "directory-call")
        .unwrap();
    assert!(
        directory["content"]
            .as_str()
            .unwrap()
            .contains("共 204 页匹配，本批 10 页")
    );
    assert!(
        messages
            .iter()
            .any(|message| message["content"] == "保留上一轮约束")
    );
    let mut unbounded = requests[1].clone();
    let old_directory: String = store
        .list_wiki_pages(None, None)
        .unwrap()
        .iter()
        .map(|page| {
            format!(
                "- {}（{}，slug: {}）：{}\n",
                page.title, page.kind, page.slug, page.summary
            )
        })
        .collect();
    let tool_message = unbounded["messages"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|message| message["tool_call_id"] == "directory-call")
        .unwrap();
    tool_message["content"] = Value::String(old_directory.clone());
    // R2.5 通用恢复（2026-11-05）：旧式全量目录不再触发整轮拒绝——预算层
    // 把最大的近期工具结果带披露地截断到预算内（永不拒绝）。目录分页仍是
    // 首选：上面的完整 10 页列表语义完整，而这里模型只拿到被截断的目录
    // 头部与「重新分页」提示，需要再次读取。
    let fitted = crate::ai::budget::fit_request("deepseek-flash", &mut unbounded, 131072, 8192)
        .expect("带披露截断后应回到预算内");
    assert!(fitted <= 116327);
    let fitted_directory = unbounded["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["tool_call_id"] == "directory-call")
        .unwrap()["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        fitted_directory.contains("工具结果因超过请求预算被截断"),
        "应带自明截断声明"
    );
    let old_head: String = old_directory.chars().take(60).collect();
    assert!(
        fitted_directory.starts_with(&old_head),
        "头部保留旧目录开头（截断只砍尾部）"
    );
    assert!(fitted_directory.len() < old_directory.len());
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn short_new_conversation_fits_conservative_32k_budget() {
    let question = "明天就放国庆的假了，我其实挺讨厌放这种假的";
    let (url, server) = protocol_http_fixture(vec![(
        200,
        json!({"choices":[{"message":{"content":"你说讨厌这种假，是调休打乱了节奏，还是假期本身让你不自在？"},"finish_reason":"stop"}]}),
    )]);
    let (store, path) = temporary_database();
    store
        .upsert_ai_provider_config(&url, "fixture", "fixture-key")
        .unwrap();
    let conv = store.create_conversation(None, None).unwrap();
    store.send_message(&conv, "user", question, None).unwrap();
    generate_conversation_reply(&conv, &store, None).unwrap();
    let requests = server.join().unwrap();
    let request = &requests[0];
    let count = crate::ai::budget::input_tokens("unknown", request);
    eprintln!(
        "short conversation conservative input={count}, tools_bytes={}",
        request["tools"].to_string().len()
    );
    assert!(
        request["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["role"] == "user" && m["content"] == question)
    );
    drop(store);
    let _ = std::fs::remove_file(path);
    // 生成过程本身可能因歷史+固定段贴线而报 RequestBudgetError（见
    // generate 校验零余量），本断言守护的是：短会话全量请求不得远超预算，
    // 且工具清单自身不膨胀：tools JSON 估算 token 有硬上限（千级膨胀
    // 会在此显式失败）。常规短会话的请求大头是 tools+系统提示。
    let limit = crate::ai::budget::input_limit(32768, 4096).unwrap() + 4096;
    if count > limit {
        panic!("short input exceeds 32K request budget: {count} > {limit}");
    }
    assert!(!request.to_string().contains("可用工具（name：用途）"));
    let messages = request["messages"].as_array().unwrap();
    assert_eq!(
        messages
            .iter()
            .filter(|m| m["content"]
                .as_str()
                .is_some_and(|c| c.starts_with("<current_time>")))
            .count(),
        1
    );
    assert!(messages.iter().any(|m| {
        m["content"]
            .as_str()
            .is_some_and(|c| c.contains("User sent:"))
    }));
    for message in messages {
        assert!(message.get("message_time").is_none());
        assert!(message.get("sampled_time").is_none());
        assert!(message.get("time_reminder").is_none());
    }
}

#[test]
fn local_budget_error_does_not_retry_as_text_or_pollute_context() {
    struct BudgetFailure(std::cell::Cell<usize>);
    impl AiProvider for BudgetFailure {
        fn generate_reply_with_tools(
            &self,
            _: Vec<ContextMessage>,
            _: Option<&[ToolSpec]>,
        ) -> Result<AiReply> {
            self.0.set(self.0.get() + 1);
            Err(crate::ai::budget::RequestBudgetError("fixture budget exceeded".into()).into())
        }
    }
    let (store, path) = temporary_database();
    let conv = store.create_conversation(None, None).unwrap();
    let mut context = vec![ContextMessage::new(
        "user",
        "明天就放国庆的假了，我其实挺讨厌放这种假的",
    )];
    let before = context[0].content.clone();
    let provider = BudgetFailure(std::cell::Cell::new(0));
    let error = run_agent_loop(
        &provider,
        "test-provider",
        &mut context,
        &ToolRegistry::default(),
        &store,
        &conv,
        chrono::Utc::now(),
    )
    .err()
    .unwrap();
    assert!(
        error
            .downcast_ref::<crate::ai::budget::RequestBudgetError>()
            .is_some()
    );
    assert_eq!(provider.0.get(), 1);
    assert_eq!(context.len(), 1);
    assert_eq!(context[0].content, before);
    let next = RecordingProvider::new(vec![AiReply::text("听起来这种假期并不让你期待。")]);
    run_agent_loop(
        &next,
        "test-provider",
        &mut context,
        &ToolRegistry::default(),
        &store,
        &conv,
        chrono::Utc::now(),
    )
    .unwrap();
    assert!(next.requests.borrow()[0].1);
    assert!(
        !next.requests.borrow()[0]
            .0
            .iter()
            .any(|m| m.content == TEXT_PROTOCOL_NUDGE)
    );
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn short_main_stream_input_survives_424_with_32k_fallback() {
    let (failed_url, failed_server) = protocol_http_fixture(vec![(
        424,
        json!({"error":{"code":"bad_response_status_code","type":"upstream_error"}}),
    )]);
    let answer = "这次放假好像并没有让你轻松下来。";
    let (url, server) = protocol_http_fixture(vec![(
        200,
        json!({"choices":[{"message":{"content":answer},"finish_reason":"stop"}]}),
    )]);
    let (store, path) = temporary_database();
    let first = store
        .save_ai_provider_config(
            None,
            "first",
            "openai-compatible",
            &failed_url,
            "fixture",
            "fixture-key",
            0.7,
            Some(4096),
        )
        .unwrap();
    let fallback = store
        .save_ai_provider_config(
            None,
            "fallback",
            "openai-compatible",
            &url,
            "fixture",
            "fixture-key",
            0.7,
            Some(4096),
        )
        .unwrap();
    store.set_active_ai_provider_config(&first).unwrap();
    let conv = store
        .create_conversation(Some("主对话流"), Some("diary"))
        .unwrap();
    let question = "明天就放国庆的假了，我其实挺讨厌放这种假的";
    store
        .submit_conversation_input(&conv, question, Some("holiday-budget-fixture"))
        .unwrap();
    assert_eq!(
        generate_conversation_reply(&conv, &store, None).unwrap(),
        answer
    );
    let failed = failed_server.join().unwrap();
    let requests = server.join().unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(requests.len(), 1);
    assert_eq!(failed[0]["messages"], requests[0]["messages"]);
    assert!(requests[0]["tools"].is_array());
    assert!(crate::ai::budget::input_tokens("fixture", &requests[0]) <= 27034);
    assert!(!requests[0].to_string().contains("record_event"));
    // failover 落点现在写 ai_provider_runtime_active（本机事实，迁移 55），
    // 不再改写 is_active——is_active 只表达用户显式激活。校验运行时落点。
    let runtime_head: String = store
        .connection
        .query_row(
            "SELECT config_id FROM ai_provider_runtime_active WHERE singleton=1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(runtime_head, fallback);
    assert_eq!(store.list_events().unwrap().len(), 1);
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn missing_call_recovers_through_text_tools_without_duplicate_drafts() {
    let (store, path) = temporary_database();
    let conv = store.create_conversation(Some("test"), None).unwrap();
    let mut context = vec![ContextMessage::new("user", "整理视频方案并存进知识库")];
    let provider = RecordingProvider::new(vec![
        missing_call_reply(),
        AiReply::text(
            "[工具调用]{\"name\":\"save_knowledge_draft\",\"arguments\":{\"title\":\"视频方案\",\"content_md\":\"固定镜头，保持纹理。\"}}",
        ),
        AiReply::text("视频方案草稿已整理，确认后保存。"),
    ]);
    let result = run_agent_loop(
        &provider,
        "test-provider",
        &mut context,
        &ToolRegistry::default(),
        &store,
        &conv,
        chrono::Utc::now(),
    )
    .unwrap();
    assert_eq!(result.content, "视频方案草稿已整理，确认后保存。");
    assert_eq!(result.rounds_used, 3);
    assert_eq!(result.empty_retries, 0);
    assert_eq!((result.prompt_tokens, result.completion_tokens), (200, 43));
    let requests = provider.requests.borrow();
    assert_eq!(
        requests.iter().map(|r| r.1).collect::<Vec<_>>(),
        vec![true, false, false]
    );
    assert_eq!(
        requests[0]
            .0
            .iter()
            .filter(|m| m.content.starts_with("可用工具（name：用途）"))
            .count(),
        0
    );
    for request in &requests[1..2] {
        assert_eq!(
            request
                .0
                .iter()
                .filter(|m| m.content.starts_with("可用工具（name：用途）"))
                .count(),
            1
        );
    }
    assert!(
        requests[1]
            .0
            .iter()
            .any(|m| m.content == TEXT_PROTOCOL_NUDGE)
    );
    assert!(
        requests[2]
            .0
            .iter()
            .any(|m| m.content.contains("视频方案") && m.role == "system")
    );
    assert!(!requests[2].1, "最终答复轮不应提供工具");
    assert_eq!(
        store.pending_actions_for_conversation(&conv).unwrap().len(),
        1
    );
    assert!(store.list_wiki_pages(None, None).unwrap().is_empty());
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn repeated_missing_calls_finalize_in_three_requests_with_original_task() {
    let (store, path) = temporary_database();
    let conv = store.create_conversation(Some("test"), None).unwrap();
    let request = "完善视频方案，保存完整草稿";
    store.send_message(&conv, "user", request, None).unwrap();
    let mut context = vec![ContextMessage::new("user", request)];
    let provider = RecordingProvider::new(vec![missing_call_reply(); 3]);
    let result = run_agent_loop(
        &provider,
        "test-provider",
        &mut context,
        &ToolRegistry::default(),
        &store,
        &conv,
        chrono::Utc::now(),
    )
    .unwrap();
    assert_eq!(result.rounds_used, 3);
    assert_eq!((result.prompt_tokens, result.completion_tokens), (600, 129));
    assert!(result.content.contains("完善视频方案"));
    assert!(!result.content.contains("模型"));
    assert!(!future_promise_detected(&result.content));
    let requests = provider.requests.borrow();
    assert_eq!(
        requests.iter().map(|r| r.1).collect::<Vec<_>>(),
        vec![true, false, false]
    );
    assert!(
        requests[2]
            .0
            .iter()
            .any(|m| m.content == FINAL_ANSWER_NUDGE)
    );
    assert!(
        store
            .pending_actions_for_conversation(&conv)
            .unwrap()
            .is_empty()
    );
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn oversized_activation_rejects_batch_before_first_write() {
    for native in [true, false] {
        let write = json!({"name":"save_knowledge_draft","arguments":{"title":"额度预检","content_md":"先检查整批额度"}});
        let enable = json!({"name":"enable_tools","arguments":{"skills":["goal-management"]}});
        let message = if native {
            let calls = [write,enable].iter().enumerate().map(|(i,call)| json!({"id":format!("c{i}"),"type":"function","function":{"name":call["name"],"arguments":call["arguments"].to_string()}})).collect::<Vec<_>>();
            json!({"tool_calls":calls})
        } else {
            json!({"content":format!("[工具调用]{write}\n[工具调用]{enable}")})
        };
        let (url, server) = protocol_http_fixture(vec![(
            200,
            json!({"choices":[{"message":message,"finish_reason":if native {"tool_calls"} else {"stop"}}]}),
        )]);
        let (store, path) = temporary_database();
        let mut settings = store.context_budget_settings().unwrap();
        settings.tool_result_limit = Some(1);
        store.save_context_budget_settings(settings).unwrap();
        store
            .upsert_ai_provider_config(&url, "fixture", "fixture-key")
            .unwrap();
        let conv = store.create_conversation(None, None).unwrap();
        store
            .send_message(&conv, "user", "整理方案并保存草稿", None)
            .unwrap();
        let answer = generate_conversation_reply(&conv, &store, None).unwrap();
        assert!(answer.contains("save_knowledge_draft") && answer.contains("enable_tools"));
        assert_eq!(server.join().unwrap().len(), 1);
        assert!(
            store
                .pending_actions_for_conversation(&conv)
                .unwrap()
                .is_empty()
        );
        drop(store);
        let _ = std::fs::remove_file(path);
    }
}

#[test]
fn smaller_failover_channel_reprojects_saved_rule_and_pairs_write_receipt() {
    let (mut store, _path) = temporary_database();
    let conv = store.create_conversation(None, None).unwrap();
    let input = store
        .send_message(
            &conv,
            "user",
            "帮我草拟周末发通知的待办并参考相关条款",
            None,
        )
        .unwrap();
    let run = store
        .create_chat_run(&conv, &input, "two windows", "owner")
        .unwrap();
    store.chat_run_identity = Some(crate::ai::generation::RunIdentity {
        id: run.id.clone(),
        owner: "owner".into(),
        started_at: std::time::Instant::now(),
    });
    store
        .add_rule(
            &"行文中需要明确授权条件。".repeat(5000),
            crate::storage::RuleStatus::Active,
            None,
        )
        .unwrap();
    let calls=[("en","enable_tools",json!({"skills":["todo-actions"]})),("write","create_todo",json!({"title":"起草通知"})),("rule","list_rules",json!({}))].map(|(id,name,args)| json!({"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}}));
    let (large, server_a) = protocol_http_fixture(vec![
        (
            200,
            json!({"choices":[{"message":{"tool_calls":calls},"finish_reason":"tool_calls"}]}),
        ),
        (503, json!({"error":{"message":"temporarily unavailable"}})),
    ]);
    let (small, server_b) = protocol_http_fixture(vec![(
        200,
        json!({"choices":[{"message":{"content":"这条待办已草拟，请在审批卡中核对。"},"finish_reason":"stop"}]}),
    )]);
    store
        .upsert_ai_provider_config(&large, "deepseek-flash", "fixture")
        .unwrap();
    store
        .save_ai_provider_config(
            None,
            "small",
            "openai-compatible",
            &small,
            "deepseek-flash",
            "fixture",
            0.0,
            Some(4096),
        )
        .unwrap();
    let mut configs = store.list_ai_provider_configs_for_runtime().unwrap();
    for c in &mut configs {
        c.context_window = Some(if c.base_url == large { 128000 } else { 24000 });
    }
    configs.sort_by_key(|c| c.base_url != large);
    generate_with_provider_configs(
        &conv,
        &store,
        Some(ConversationConfig {
            memory_type: MemoryType::Simple { max_messages: 5 },
            ..Default::default()
        }),
        configs,
    )
    .unwrap();
    let sent = server_a.join().unwrap();
    let next = server_b.join().unwrap();
    let original = sent[1]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["tool_call_id"] == "rule")
        .unwrap()["content"]
        .as_str()
        .unwrap();
    let messages = next[0]["messages"].as_array().unwrap();
    let receipt = messages
        .iter()
        .find(|m| m["tool_call_id"] == "rule")
        .unwrap()["content"]
        .as_str()
        .unwrap();
    assert!(
        receipt.len() < original.len(),
        "first small-channel request should use compact receipt"
    );
    let receipt: Value = serde_json::from_str(receipt).unwrap();
    let saved = store
        .completed_tool_exchange(&conv, receipt["message_id"].as_str().unwrap())
        .unwrap();
    assert_eq!(receipt["content_hash"], saved.basis);
    assert_eq!(
        serde_json::from_str::<Value>(&saved.content).unwrap()["result"]["content"],
        original
    );
    for id in ["write", "rule"] {
        let index = messages
            .iter()
            .position(|m| m["tool_call_id"] == id)
            .unwrap();
        assert_eq!(messages[index - 1]["tool_calls"][0]["id"], id);
    }
    assert_eq!(
        store.pending_actions_for_conversation(&conv).unwrap().len(),
        1
    );
    let used = crate::ai::budget::input_tokens("deepseek-flash", &next[0]);
    assert!(used + next[0]["max_tokens"].as_u64().unwrap() as usize <= 24000);
}

#[test]
fn repeated_oversized_read_batch_stops_with_gap_in_both_protocols() {
    for native in [true, false] {
        let call = json!({"name":"list_rules","arguments":{}});
        let message = if native {
            json!({"tool_calls":[{"id":"read1","type":"function","function":{"name":"list_rules","arguments":"{}"}}]})
        } else {
            json!({"content":format!("[工具调用]{call}")})
        };
        let response = json!({"choices":[{"message":message,"finish_reason":if native {"tool_calls"} else {"stop"}}]});
        let (url, server) = protocol_http_fixture(vec![(200, response.clone()), (200, response)]);
        let (store, path) = temporary_database();
        let mut settings = store.context_budget_settings().unwrap();
        settings.tool_result_limit = Some(1);
        store.save_context_budget_settings(settings).unwrap();
        store.upsert_ai_provider_config(&url, "fixture", "fixture-key").unwrap();
        let conv = store.create_conversation(None, None).unwrap();
        store.send_message(&conv, "user", "帮我分析接下来怎么安排工作", None).unwrap();
        let answer = generate_conversation_reply(&conv, &store, None).unwrap();
        assert!(answer.contains("list_rules"), "{answer}");
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 2);
        // Rejected batches never enter the protocol history as unmatched calls.
        let next = &requests[1];
        assert!(next["messages"].as_array().unwrap().iter().all(|m| m.get("tool_calls").is_none() && m["role"] != "tool"));
        assert!(store.pending_actions_for_conversation(&conv).unwrap().is_empty());
        drop(store);
        let _ = std::fs::remove_file(path);
    }
}
