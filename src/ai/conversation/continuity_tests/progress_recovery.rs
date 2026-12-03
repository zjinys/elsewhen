use super::super::super::*;
use super::native_reply;
use super::*;

#[test]
fn title_correction_after_background_delivery_uses_its_linked_original_request() {
    let (store, path) = temporary_database();
    let conv = store.create_conversation(None, None).unwrap();
    let original = "看看知识库的小红书资料，整理运营教程";
    let input = store.send_message(&conv, "user", original, None).unwrap();
    store
        .send_message(&conv, "assistant", "已加入后台任务", None)
        .unwrap();
    store
        .send_message(&conv, "user", "你好，打个招呼", None)
        .unwrap();
    store
        .send_message(&conv, "assistant", "你好", None)
        .unwrap();
    let tx = store.begin_write_transaction().unwrap().unwrap();
    store
        .insert_message_with_kind(
            &conv,
            "assistant",
            "已完成教程 [[query-result-example]]",
            None,
            Some(&input),
            "background_result",
            Some("task"),
        )
        .unwrap();
    tx.commit().unwrap();
    let correction = store
        .send_message(
            &conv,
            "user",
            "《小红书版权》这篇也相关，你是不是漏了？",
            None,
        )
        .unwrap();
    let snapshot = store.snapshot_for_input(&conv, &correction).unwrap();
    let followup = FollowUp::load(&snapshot, &conv).unwrap().unwrap();
    assert_eq!(followup.request, original);
    assert!(followup.unresolved);
    assert_eq!(followup.additional_queries, ["小红书版权"]);
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn read_only_request_cannot_end_with_repeated_future_promises() {
    let (store, path) = temporary_database();
    let conv = store.create_conversation(Some("test"), None).unwrap();
    let mut context = vec![ContextMessage::new("user", "分析这份发布方案")];
    let provider = RecordingProvider::new(vec![
        AiReply::text("我去处理，一会给你回复。"),
        AiReply::text("请稍等，我先去查一下。"),
        AiReply::text("稍后给你结果。"),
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
    assert!(result.content.contains("发布方案"));
    assert!(result.content.contains("还没有完成"));
    assert!(!future_promise_detected(&result.content));
    assert!(!result.content.contains("模型"));
    assert!(
        !provider.requests.borrow().last().unwrap().1,
        "final request must disable tools"
    );
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn echoed_empty_model_errors_do_not_replace_a_progress_answer() {
    let (store, path) = temporary_database();
    let conv = store.create_conversation(Some("test"), None).unwrap();
    for (role, text) in [
        ("user", "改进这份视频 prompt"),
        ("assistant", "我去做，一会给你回复"),
        ("user", "？"),
    ] {
        store.send_message(&conv, role, text, None).unwrap();
    }
    let mut context = vec![ContextMessage::new("user", "？")];
    let provider = RecordingProvider::new(vec![
        AiReply::text("抱歉，模型回复了空内容。"),
        AiReply::text("模型没有返回内容，请再发一次。"),
        AiReply::text("抱歉，模型返回空内容。"),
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
    assert!(result.content.contains("改进这份视频 prompt"));
    assert!(!result.content.contains("模型"));
    assert!(!result.content.contains("请再发"));
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn question_marks_recover_original_task_across_legacy_empty_replies_and_restart() {
    let (store, path) = temporary_database();
    let conv = store.create_conversation(Some("test"), None).unwrap();
    let original = "合并这两份视频 prompt，保留稳定镜头并生成派生稿";
    for (role, text) in [
        ("user", original),
        ("assistant", "我准备整理一下，稍等片刻。"),
        ("user", "？"),
        ("assistant", "抱歉，模型没有返回内容，请重试一次。"),
        ("user", "搞定了吗？"),
    ] {
        store.send_message(&conv, role, text, None).unwrap();
    }
    drop(store);
    let store = Store::open(&path).unwrap();
    let followup = FollowUp::load(&store, &conv).unwrap().unwrap();
    assert_eq!(followup.request, original);
    assert!(followup.unresolved);
    let fallback = progress_fallback(
        &store,
        &conv,
        &[ContextMessage::new("user", "搞定了吗？")],
        &[],
        None,
    )
    .unwrap();
    assert!(fallback.contains(original));
    assert!(!fallback.contains("请把"));
    assert!(!fallback.contains("模型"));
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn progress_recovery_handles_old_failure_variants_and_unanswered_new_requests() {
    let (store, path) = temporary_database();
    for failure in [
        "抱歉，模型回复了空内容。",
        "模型返回了空内容，请再试一次。",
        "模型返回空内容。",
    ] {
        let conv = store.create_conversation(Some("test"), None).unwrap();
        for (role, text) in [
            ("user", "改进这份视频 prompt"),
            ("assistant", failure),
            ("user", "？"),
        ] {
            store.send_message(&conv, role, text, None).unwrap();
        }
        assert!(FollowUp::load(&store, &conv).unwrap().unwrap().unresolved);
    }
    let conv = store.create_conversation(Some("test"), None).unwrap();
    for (role, text) in [
        ("user", "解释什么是固定镜头"),
        ("assistant", "固定镜头是保持机位不动进行拍摄。"),
        ("user", "帮我改进这份新的视频 prompt"),
        ("user", "？"),
    ] {
        store.send_message(&conv, role, text, None).unwrap();
    }
    let followup = FollowUp::load(&store, &conv).unwrap().unwrap();
    assert_eq!(followup.request, "帮我改进这份新的视频 prompt");
    assert!(followup.unresolved, "旧任务的答复不能算作新任务已完成");
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn source_title_correction_continues_original_library_request_but_respects_replacement() {
    let (store, _path) = temporary_database();
    let conv = store.create_conversation(None, None).unwrap();
    let original = "总结知识库中小红书运营与涨粉的方法";
    for (role, text) in [
        ("user", original),
        ("assistant", "找到了部分目录。"),
        ("user", "《小红书涨粉第二篇》不算相关吗，你漏了这篇"),
    ] {
        store.send_message(&conv, role, text, None).unwrap();
    }
    let followup = FollowUp::load(&store, &conv).unwrap().unwrap();
    assert_eq!(followup.request, original);
    assert_eq!(followup.additional_queries, vec!["小红书涨粉第二篇"]);
    assert!(followup.unresolved);
    store.send_message(&conv, "user", "不用了", None).unwrap();
    store
        .send_message(&conv, "user", "《小红书涨粉第三篇》也是相关的", None)
        .unwrap();
    assert!(FollowUp::load(&store, &conv).unwrap().is_none());
    store
        .send_message(&conv, "user", "解释 SQLite 的事务", None)
        .unwrap();
    store
        .send_message(&conv, "user", "《数据库第三篇》漏了这篇", None)
        .unwrap();
    assert!(FollowUp::load(&store, &conv).unwrap().is_none());
}

#[test]
fn unrelated_question_or_cancel_does_not_restart_an_old_task() {
    let (store, path) = temporary_database();
    let conv = store.create_conversation(Some("test"), None).unwrap();
    store.send_message(&conv, "user", "？", None).unwrap();
    assert!(FollowUp::load(&store, &conv).unwrap().is_none());
    for (role, text) in [
        ("user", "帮我整理原文"),
        ("assistant", "请稍等"),
        ("user", "不用了"),
        ("user", "？"),
    ] {
        store.send_message(&conv, role, text, None).unwrap();
    }
    assert!(FollowUp::load(&store, &conv).unwrap().is_none());
    store
        .send_message(&conv, "user", "解释什么是 SQLite？", None)
        .unwrap();
    assert!(FollowUp::load(&store, &conv).unwrap().is_none());
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn empty_retry_preserves_native_protocol_and_counts_both_requests() {
    let (store, path) = temporary_database();
    let conv = store.create_conversation(Some("test"), None).unwrap();
    let with_usage = |body: &str, n| AiReply {
        content: body.into(),
        tool_calls: vec![],
        model: None,
        usage: Some(TokenUsage {
            prompt_tokens: n,
            completion_tokens: 10,
            total_tokens: n + 10,
            prompt_cached_tokens: None,
        }),
        reasoning_content: None,
        finish_reason: None,
    };
    let provider = RecordingProvider::new(vec![with_usage("", 200), with_usage("这是答复", 300)]);
    let mut context = vec![ContextMessage::new("user", "你好")];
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
    assert_eq!((result.prompt_tokens, result.completion_tokens), (500, 20));
    assert_eq!(result.rounds_used, 2);
    assert!(provider.requests.borrow().iter().all(|(_, tools)| *tools));
    drop(store);
    let _ = std::fs::remove_file(path);
}

/// 事故 2026-10-18 根因 A：run 没能生成答复时，知识检索结果曾被拼成
/// 「已取得的结果：…」顶包。自动兜底必须只产诚实失败消息。
#[test]
fn automatic_failure_fallback_never_passes_tool_results_off_as_an_answer() {
    let (store, path) = temporary_database();
    let conv = store.create_conversation(Some("test"), None).unwrap();
    let page =
        crate::wiki::save_text_page("糖尿病足预警方案正文", Some("病程数据"), &[], &store).unwrap();
    let mut context = vec![ContextMessage::new("user", "糖尿病足预警这个具体怎么做呢")];
    let provider = RecordingProvider::new(vec![
        native_reply("", "get_wiki_page", json!({"slug": page.slug})),
        AiReply::text(""),
        AiReply::text(""),
        AiReply::text(""),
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
    // 点名原请求 + 承认没完成，不把检索到的整页内容当成回答
    assert!(result.content.contains("糖尿病足预警这个具体怎么做呢"));
    assert!(result.content.contains("这一轮还没有完成"));
    assert!(!result.content.contains("糖尿病足预警方案正文"));
    assert!(!result.content.contains("knowledge_candidates"));
    assert!(!result.content.contains("snapshot_id"));
    drop(store);
    let _ = std::fs::remove_file(path);
}

/// 事故 2026-10-18 P1-A：只有用户显式追问进展时，才允许把工具结果
/// 作为已知材料汇报；自动触发永远只产诚实失败消息。
#[test]
fn only_explicit_progress_questions_may_report_known_results() {
    let (store, path) = temporary_database();
    let conv = store.create_conversation(Some("test"), None).unwrap();
    store
        .send_message(&conv, "user", "把发布清单整理一版", None)
        .unwrap();
    let call = ToolCall::new("search_notes", json!({"query": "发布清单"}));
    let results = vec![ToolResultMsg::ok(&call, "发布清单的检查要点正文".into())];
    let automatic = progress_fallback(
        &store,
        &conv,
        &[ContextMessage::new("user", "把发布清单整理一版")],
        &results,
        Some("生成没有产出可用答复。"),
    )
    .unwrap();
    assert!(automatic.contains("把发布清单整理一版"));
    assert!(automatic.contains("这一轮还没有完成"));
    assert!(!automatic.contains("发布清单的检查要点正文"));
    store
        .send_message(&conv, "user", "搞定了吗？", None)
        .unwrap();
    let explicit = progress_fallback(
        &store,
        &conv,
        &[ContextMessage::new("user", "搞定了吗？")],
        &results,
        None,
    )
    .unwrap();
    assert!(explicit.contains("发布清单的检查要点正文"));
    assert!(!explicit.contains("这一轮还没有完成"));
    drop(store);
    let _ = std::fs::remove_file(path);
}

/// 合成结果的候选页不带摘录：追问进展时汇报的是逐字证据，不是空白，也不是
/// 原始 JSON。
#[test]
fn progress_reports_show_synthesized_evidence_as_quotes_not_raw_json() {
    let (store, path) = temporary_database();
    let conv = store.create_conversation(Some("test"), None).unwrap();
    for (role, text) in [
        ("user", "比较两份方案的回滚要求"),
        ("assistant", "我先看一下，稍后回复。"),
        ("user", "搞定了吗？"),
    ] {
        store.send_message(&conv, role, text, None).unwrap();
    }
    let call = ToolCall::new("synthesize_knowledge", json!({}));
    let results = vec![ToolResultMsg::ok(
        &call,
        json!({
            "knowledge_candidates":[{"page_slug":"method/a","title":"方案甲","excerpt":""}],
            "evidence":[{"q":[0],"kind":"limitation","page_slug":"method/a",
                "start_char":10,"end_char":20,"quote":"失败必须整体回滚。","note":"回滚要求"}],
            "coverage":{"chunks_read":1}
        })
        .to_string(),
    )];
    let report = progress_fallback(
        &store,
        &conv,
        &[ContextMessage::new("user", "搞定了吗？")],
        &results,
        None,
    )
    .unwrap();
    assert!(report.contains("方案甲 [[kb:method/a]]"));
    assert!(report.contains("失败必须整体回滚。"));
    assert!(!report.contains("knowledge_candidates"));
    assert!(!report.contains("start_char"));
    drop(store);
    let _ = std::fs::remove_file(path);
}

/// 事故 2026-10-18 根因 B：用户确认后的失败必须点名「答应的事没做到」。
#[test]
fn failure_notice_quotes_request_and_admits_unfulfilled_promise() {
    let (store, path) = temporary_database();
    let conv = store.create_conversation(Some("test"), None).unwrap();
    for (role, text) in [
        ("user", "把 ESP32 糖尿病监测的思路整理进产品灵感页"),
        ("assistant", "我这就把这块整理成一条灵感记录。"),
        ("user", "好"),
    ] {
        store.send_message(&conv, role, text, None).unwrap();
    }
    let notice = failure_notice(&store, &conv, "本轮必要上下文超过预算；请缩小任务范围").unwrap();
    assert!(notice.contains("把 ESP32 糖尿病监测的思路整理进产品灵感页"));
    assert!(notice.contains("这一轮还没有完成"));
    assert!(notice.contains("同样没有做到"));
    assert!(!notice.contains("已保存"));
    // 失败说明之后追问进展，必须判定为还没完成并接上原任务
    assert!(FollowUp::load(&store, &conv).unwrap().is_none());
    drop(store);
    let _ = std::fs::remove_file(path);
}

/// 事故 2026-11-02：用户回复「保存」（确认词）后生成失败，兑底消息
/// 却点名上一个问题让用户「说继续」——确认词失败必须说「保存没生效」。
#[test]
fn confirmation_failure_says_save_not_applied_not_question_pending() {
    let (store, path) = temporary_database();
    let conv = store.create_conversation(Some("test"), None).unwrap();
    for (role, text) in [
        ("user", "优化我的三阶段目标"),
        ("assistant", "优化好了。说「保存」我就会草拟页面供你确认。"),
        ("user", "保存"),
    ] {
        store.send_message(&conv, role, text, None).unwrap();
    }
    let notice = failure_notice(&store, &conv, "生成没有产出可用答复").unwrap();
    assert!(notice.contains("「保存」"));
    assert!(notice.contains("没有生效"));
    assert!(notice.contains("优化我的三阶段目标"));
    assert!(notice.contains("审阅卡"));
    assert!(!notice.contains("再说一次「保存」"), "自然语言不能授权保存");
    // 不能套「问题还挂着说继续」的模板误导用户
    assert!(!notice.contains("说「继续」"));
    assert!(!notice.contains("这一轮还没有完成"));
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn followup_full_request_reaches_http_provider_after_memory_compression() {
    use std::io::{BufRead, Read, Write};
    let (store, path) = temporary_database();
    let conv = store.create_conversation(Some("test"), None).unwrap();
    let original = format!(
        "请改进视频 prompt，保留以下要求：{}",
        "保持稳定镜头和刺绣纹理。".repeat(80)
    );
    for (role, text) in [
        ("user", original.as_str()),
        ("assistant", "我去处理，一会给你回复。"),
        ("user", "？"),
    ] {
        store.send_message(&conv, role, text, None).unwrap();
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    // This fixture tests original-request recovery, not a long completion.
    // Keep its output reserve explicit; the separate 32K regression covers
    // default-budget requests with the required time context included.
    store
        .save_ai_provider_config(
            None,
            "default",
            "openai-compatible",
            &format!("http://{}/v1", listener.local_addr().unwrap()),
            // deepseek 系：default_window 65536 / default_output 8192，
            // 保证固定指令 + 原始请求 + 工具 schema 仍在预算内。
            "deepseek-flash",
            "test-key",
            0.7,
            Some(512),
        )
        .unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse::<usize>().unwrap();
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let request: Value = serde_json::from_slice(&body).unwrap();
        let response = json!({"model":"fixture", "choices":[{"message":{"content":"上一条还没有交付。这是保留稳定镜头后的完整改进稿：固定机位，逐步形成刺绣纹理。"}}]}).to_string();
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", response.len(), response).unwrap();
        request
    });
    let answer = generate_conversation_reply(
        &conv,
        &store,
        Some(ConversationConfig {
            memory_type: MemoryType::SlidingWindow,
            provider_type: ProviderType::OpenAiCompatible,
        }),
    )
    .unwrap();
    let request = server.join().unwrap();
    let recalled = request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| {
            m["content"]
                .as_str()
                .unwrap_or("")
                .contains("original_request")
        })
        .unwrap();
    assert!(recalled["content"].as_str().unwrap().contains(&original));
    assert!(answer.contains("完整改进稿"));
    assert!(
        store
            .list_messages(&conv)
            .unwrap()
            .iter()
            .any(|m| m.role == "user" && m.content == "？")
    );
    drop(store);
    let _ = std::fs::remove_file(path);
}
