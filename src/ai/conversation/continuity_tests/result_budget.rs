use super::super::super::*;
use super::native_reply;
use super::*;

/// 只报告固定余量的 provider：模拟上下文快满的一轮。
struct TightProvider {
    inner: RecordingProvider,
    headroom: usize,
}

struct SustainedProvider {
    real: OpenAiCompatibleProvider,
    steps: std::cell::Cell<usize>,
    hash: String,
}

impl AiProvider for SustainedProvider {
    fn request_budget_report(
        &self,
        messages: &[ContextMessage],
        tools: Option<&[ToolSpec]>,
    ) -> Result<Option<crate::ai::budget::BudgetReport>> {
        self.real.request_budget_report(messages, tools)
    }
    fn fits_request(&self, messages: &[ContextMessage]) -> Result<bool> {
        self.real.fits_request(messages)
    }
    fn input_headroom(
        &self,
        messages: &[ContextMessage],
        tools: Option<&[ToolSpec]>,
    ) -> Result<Option<(usize, String)>> {
        self.real.input_headroom(messages, tools)
    }
    fn reserve_tool_results(
        &self,
        messages: &mut Vec<ContextMessage>,
        tools: Option<&[ToolSpec]>,
        reserve: usize,
    ) -> Result<()> {
        self.real.reserve_tool_results(messages, tools, reserve)
    }
    fn generate_reply_with_tools(
        &self,
        messages: Vec<ContextMessage>,
        tools: Option<&[ToolSpec]>,
    ) -> Result<AiReply> {
        let report = self.real.request_budget_report(&messages, tools)?.unwrap();
        assert!(report.input_tokens_after <= report.input_limit.unwrap());
        assert_eq!(report.outcome, "ready");
        crate::ai::budget::validate_context_exchanges(&messages)?;
        if messages.iter().any(|message| {
            serde_json::from_str::<Value>(&message.content)
                .is_ok_and(|value| value["kind"].as_str().is_some())
        }) {
            return Ok(AiReply::text(json!({"goals":["持续核对资料"],"constraints":["禁止修改原文"],"facts":[],"decisions":[],"unfinished":["继续核对，未执行写入"]}).to_string()));
        }
        let step = self.steps.get();
        self.steps.set(step + 1);
        match step % 3 {
            0 => Ok(native_reply(
                "",
                "search_knowledge_base",
                json!({"query":"capacityfixture"}),
            )),
            1 => {
                let result = messages
                    .iter()
                    .rev()
                    .find(|message| message.role == "tool")
                    .unwrap();
                let value: Value = serde_json::from_str(&result.content)?;
                assert!(
                    value["knowledge_candidates"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|hit| hit["page_slug"] == "source/capacityfixture"
                            && hit["content_hash"] == self.hash)
                );
                Ok(native_reply(
                    "",
                    "get_wiki_page",
                    json!({"slug":"source/capacityfixture", "content_hash":self.hash}),
                ))
            }
            _ => {
                let result = messages
                    .iter()
                    .rev()
                    .find(|message| message.role == "tool")
                    .unwrap();
                let value: Value = serde_json::from_str(&result.content)?;
                assert_eq!(
                    value["knowledge_reading"]["source/capacityfixture"]["content_hash"],
                    self.hash
                );
                assert!(result.content.contains("禁止修改原文"));
                Ok(AiReply::text("该资料要求禁止修改原文。"))
            }
        }
    }
}

#[test]
fn thirty_search_read_followups_cross_checkpoints_with_real_versioned_results() {
    let (store, path) = temporary_database();
    let conversation = store.create_conversation(None, None).unwrap();
    let at = chrono::Utc::now();
    let body = "capacityfixture：禁止修改原文，先保留依据再处理。";
    let event = store
        .insert_event(crate::event::NewEvent {
            raw_text: body,
            occurred_at: at,
            recorded_at: at,
            source: "capture",
        })
        .unwrap();
    store
        .upsert_wiki_page(
            &crate::storage::WikiPageDraft {
                slug: "source/capacityfixture".into(),
                title: "capacityfixture".into(),
                content_md: body.into(),
                summary: body.into(),
                kind: "source".into(),
                tags: vec![],
                source_event_ids: vec![event],
                source_url: None,
                status: "active".into(),
                reason: "fixture".into(),
            },
            crate::storage::ContentPolicy::Always,
        )
        .unwrap();
    let provider = SustainedProvider {
        real: OpenAiCompatibleProvider::new(crate::ai::provider::OpenAiCompatibleConfig {
            model: "fixture".into(),
            context_window: Some(32768),
            max_tokens: Some(1024),
            ..Default::default()
        })
        .unwrap(),
        steps: std::cell::Cell::new(0),
        hash: crate::storage::knowledge::content_hash(body),
    };
    let registry = ToolRegistry::default();
    for round in 0..30 {
        let question = format!(
            "第{round}回合核对capacityfixture。{}",
            "本轮背景细节保持连续性。".repeat(100)
        );
        store
            .send_message(&conversation, "user", &question, None)
            .unwrap();
        let mut context =
            crate::ai::memory::prepare_uncompressed_context(&conversation, &store).unwrap();
        context.retain(|message| {
            matches!(
                message.segment.purpose,
                crate::ai::memory::SegmentPurpose::History
                    | crate::ai::memory::SegmentPurpose::Summary
            )
        });
        context.insert(
            0,
            ContextMessage::new("system", "禁止修改原文；只核对资料。"),
        );
        let answer = run_agent_loop(
            &provider,
            "fixture",
            &mut context,
            &registry,
            &store,
            &conversation,
            at,
        )
        .unwrap();
        assert!(answer.content.contains("禁止修改原文"));
        store
            .send_message(&conversation, "assistant", &answer.content, None)
            .unwrap();
    }
    assert_eq!(provider.steps.get(), 90);
    let reads: i64 = store.connection.query_row("SELECT COUNT(*) FROM chat_tool_exchanges WHERE status='succeeded' AND json_extract(call_json,'$.name') IN ('search_knowledge_base','get_wiki_page')", [], |row| row.get(0)).unwrap();
    assert_eq!(reads, 60);
    let checkpoints: i64 = store
        .connection
        .query_row("SELECT COUNT(*) FROM conversation_page_marks", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(checkpoints >= 2, "checkpoints={checkpoints}");
    let paid: i64 = store
        .connection
        .query_row(
            "SELECT COALESCE(SUM(physical_requests),0) FROM chat_compaction_attempts",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let failed: i64 = store
        .connection
        .query_row(
            "SELECT COUNT(*) FROM chat_compaction_attempts WHERE status='failed'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        failed, 0,
        "continuous work must not rely on failed compaction fallback"
    );
    assert!(paid < 64, "summary calls={paid}");
    println!("30 rounds: searches=30 reads=30 checkpoints={checkpoints} summary_calls={paid}");
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn batch_admission_rejects_before_writes_or_paid_synthesis_in_both_protocols() {
    for native in [true, false] {
        let (store, path) = temporary_database();
        let conversation = store.create_conversation(None, None).unwrap();
        let calls = vec![
            ToolCall::new("create_todo", json!({"title":"不得半批执行"})),
            ToolCall::new(
                "synthesize_knowledge",
                json!({"question":"核对资料", "sub_questions":["限制"]}),
            ),
        ];
        let mut reply = AiReply::text(String::new());
        if native {
            reply.tool_calls = calls;
        } else {
            reply.content = calls
                .iter()
                .map(|call| {
                    format!(
                        "[工具调用]{}",
                        json!({"name":call.name,"arguments":call.arguments})
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
        }
        let provider = TightProvider {
            inner: RecordingProvider::new(vec![reply]),
            headroom: 2048 + 1023,
        };
        let outcome = run_agent_loop(
            &provider,
            "fixture",
            &mut vec![ContextMessage::new("user", "创建待办并核对资料")],
            &ToolRegistry::eager(),
            &store,
            &conversation,
            chrono::Utc::now(),
        )
        .unwrap();
        assert!(outcome.content.contains("synthesize_knowledge"));
        assert!(outcome.content.contains("create_todo"));
        assert_eq!(provider.inner.requests.borrow().len(), 1);
        assert!(
            store
                .pending_actions_for_conversation(&conversation)
                .unwrap()
                .is_empty()
        );
        let exchanges: i64 = store
            .connection
            .query_row("SELECT COUNT(*) FROM chat_tool_exchanges", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(exchanges, 0);
        drop(store);
        let _ = std::fs::remove_file(path);
    }
}

#[test]
fn oversized_batch_results_keep_durable_json_and_can_be_read_within_shared_budget() {
    let (store, path) = temporary_database();
    let conversation = store.create_conversation(None, None).unwrap();
    let at = chrono::Utc::now();
    let original = "原文包含引号\"与换行\n完整保存。".repeat(1000);
    store
        .insert_event(crate::event::NewEvent {
            raw_text: &original,
            occurred_at: at,
            recorded_at: at,
            source: "capture",
        })
        .unwrap();
    let mut reply = AiReply::text(String::new());
    reply.tool_calls = (0..2)
        .map(|_| {
            ToolCall::new(
                "list_events_by_date",
                json!({"date":at.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string()}),
            )
        })
        .collect();
    let provider = TightProvider {
        inner: RecordingProvider::new(vec![reply, AiReply::text("以上是当天记录的读取位置。")]),
        headroom: 2048 + 2 * 1000,
    };
    let registry = ToolRegistry::eager();
    let mut context = vec![ContextMessage::new("user", "查看当天的事件")];
    run_agent_loop(
        &provider,
        "fixture",
        &mut context,
        &registry,
        &store,
        &conversation,
        at,
    )
    .unwrap();
    crate::ai::budget::validate_context_exchanges(&context).unwrap();
    let projected: Vec<_> = context
        .iter()
        .filter(|message| message.exchange_id.is_some())
        .collect();
    assert_eq!(projected.len(), 2);
    let mut total_tokens = 0;
    for message in projected {
        let page: Value = serde_json::from_str(&message.content).unwrap();
        total_tokens +=
            crate::ai::budget::text_tokens("fixture", &json!(message.content).to_string());
        assert!(page["next_cursor"].is_string());
        assert!(
            page["events"][0]["end"].as_u64().unwrap()
                < page["events"][0]["total"].as_u64().unwrap()
        );
        let id = message.exchange_id.as_ref().unwrap();
        let exchange = store.completed_tool_exchange(&conversation, id).unwrap();
        let saved: Value = serde_json::from_str(&exchange.content).unwrap();
        assert_eq!(saved["result"]["content"], message.content);
        let call = ToolCall::new(
            "read_conversation_history",
            json!({"source":"tool_exchange","message_id":id,"max_chars":2400}),
        );
        let result = crate::ai::tool::dispatch_with_knowledge(
            &call,
            &registry,
            &store,
            &conversation,
            &[],
            ToolRuntime {
                provider: None,
                result_budget: Some((600, "fixture")),
            },
        );
        assert!(result.success, "{}", result.content);
        assert!(
            crate::ai::budget::text_tokens("fixture", &json!(result.content).to_string()) <= 600
        );
        let excerpt: Value = serde_json::from_str(&result.content).unwrap();
        assert_eq!(excerpt["content_hash"], exchange.basis);
        let text = excerpt["text"].as_str().unwrap();
        assert!(!text.is_empty());
        assert!(exchange.content.starts_with(text));
        assert_eq!(
            excerpt["end_char"].as_u64().unwrap(),
            text.chars().count() as u64
        );
        assert_eq!(excerpt["has_more"], true);
    }
    assert!(total_tokens <= 2000);
    drop(store);
    let _ = std::fs::remove_file(path);
}

impl AiProvider for TightProvider {
    fn generate_reply_with_tools(
        &self,
        messages: Vec<ContextMessage>,
        tools: Option<&[ToolSpec]>,
    ) -> Result<AiReply> {
        self.inner.generate_reply_with_tools(messages, tools)
    }

    fn input_headroom(
        &self,
        _: &[ContextMessage],
        _: Option<&[ToolSpec]>,
    ) -> Result<Option<(usize, String)>> {
        Ok(Some((self.headroom, "fixture".into())))
    }

    fn reserve_tool_results(
        &self,
        probe: &mut Vec<ContextMessage>,
        _: Option<&[ToolSpec]>,
        _: usize,
    ) -> Result<()> {
        probe.retain(|message| message.content != "earlier decision");
        Ok(())
    }
}

#[test]
fn tool_results_are_sized_to_the_headroom_measured_before_dispatch() {
    let (store, path) = temporary_database();
    let conv = store.create_conversation(Some("test"), None).unwrap();
    let body = "需要分段读取的长手册正文。".repeat(1500);
    let at = chrono::Utc::now();
    let event = store
        .insert_event(crate::event::NewEvent {
            raw_text: &body,
            occurred_at: at,
            recorded_at: at,
            source: "capture",
        })
        .unwrap();
    store
        .upsert_wiki_page(
            &crate::storage::WikiPageDraft {
                slug: "method/manual".into(),
                title: "长手册".into(),
                content_md: body.clone(),
                summary: String::new(),
                kind: "method".into(),
                tags: vec![],
                source_event_ids: vec![event],
                source_url: None,
                status: "active".into(),
                reason: "fixture".into(),
            },
            crate::storage::ContentPolicy::Always,
        )
        .unwrap();
    let replies = || {
        vec![
            native_reply("", "get_wiki_page", json!({"slug":"method/manual"})),
            AiReply::text("手册要求分段读取。"),
        ]
    };
    // 跑一轮，取回工具结果原文。
    let read = |provider: &dyn AiProvider| -> String {
        let mut context = vec![
            ContextMessage::new("user", "earlier decision"),
            ContextMessage::new("assistant", "noted"),
            ContextMessage::new("user", "长手册里怎么说"),
        ];
        run_agent_loop(
            provider,
            "test-provider",
            &mut context,
            &ToolRegistry::default(),
            &store,
            &conv,
            chrono::Utc::now(),
        )
        .unwrap();
        context
            .iter()
            .find(|message| message.role == "tool")
            .expect("tool result")
            .content
            .clone()
    };
    let end_char = |content: &str| -> u64 {
        let value: Value = serde_json::from_str(content).unwrap();
        value["knowledge_reading"]["method/manual"]["end_char"]
            .as_u64()
            .unwrap()
    };

    // 余量 8048：留出 2048 的后续余量后，这次结果至多占 6000。
    let tight = TightProvider {
        inner: RecordingProvider::new(replies()),
        headroom: 8048,
    };
    let content = read(&tight);
    assert!(
        tight
            .inner
            .requests
            .borrow()
            .last()
            .unwrap()
            .0
            .iter()
            .any(|message| message.content == "earlier decision")
    );
    let end = end_char(&content);
    assert!((1500..8000).contains(&end), "{end}");
    assert!(
        crate::ai::budget::text_tokens("fixture", &Value::String(content.clone()).to_string())
            <= 6000
    );
    let value: Value = serde_json::from_str(&content).unwrap();
    assert_eq!(
        value["knowledge_reading"]["method/manual"]["next_offset"],
        end
    );

    // 不报余量的 provider：行为不变，返回 8000 字符。
    let plain = RecordingProvider::new(replies());
    assert_eq!(end_char(&read(&plain)), 8000);

    drop(store);
    let _ = std::fs::remove_file(path);
}

/// 连续翻页的模型：每轮从上一段的 next_offset 接着读，三轮后作答。余量由
/// 真实的 OpenAI 兼容 provider 按 64K 窗口和聊天输出预留量出（不发请求）。
struct PagingProvider {
    real: OpenAiCompatibleProvider,
    reads: std::cell::Cell<usize>,
    hash: String,
}

impl AiProvider for PagingProvider {
    fn generate_reply_with_tools(
        &self,
        messages: Vec<ContextMessage>,
        _: Option<&[ToolSpec]>,
    ) -> Result<AiReply> {
        if self.reads.get() == 3 {
            return Ok(AiReply::text("读到的部分要求分段读取。"));
        }
        self.reads.set(self.reads.get() + 1);
        let next = messages
            .iter()
            .rev()
            .filter(|message| message.role == "tool")
            .find_map(|message| serde_json::from_str::<Value>(&message.content).ok())
            .and_then(|value| value["knowledge_reading"]["method/manual"]["next_offset"].as_u64());
        Ok(native_reply(
            "",
            "get_wiki_page",
            match next {
                Some(offset) => {
                    json!({"slug":"method/manual","offset":offset,"content_hash":self.hash})
                }
                None => json!({"slug":"method/manual"}),
            },
        ))
    }

    fn input_headroom(
        &self,
        messages: &[ContextMessage],
        tools: Option<&[ToolSpec]>,
    ) -> Result<Option<(usize, String)>> {
        self.real.input_headroom(messages, tools)
    }
}

#[test]
fn consecutive_page_reads_leave_a_64k_request_that_still_fits() {
    let (store, path) = temporary_database();
    let conv = store.create_conversation(Some("test"), None).unwrap();
    let body = "五万字手册里的一句正文。".repeat(4200);
    let at = chrono::Utc::now();
    let event = store
        .insert_event(crate::event::NewEvent {
            raw_text: "手册来源",
            occurred_at: at,
            recorded_at: at,
            source: "capture",
        })
        .unwrap();
    store
        .upsert_wiki_page(
            &crate::storage::WikiPageDraft {
                slug: "method/manual".into(),
                title: "长手册".into(),
                content_md: body.clone(),
                summary: String::new(),
                kind: "method".into(),
                tags: vec![],
                source_event_ids: vec![event],
                source_url: None,
                status: "active".into(),
                reason: "fixture".into(),
            },
            crate::storage::ContentPolicy::Always,
        )
        .unwrap();
    let model = "deepseek-v4-flash";
    let output = crate::ai::budget::chat_output(model);
    let provider = PagingProvider {
        real: OpenAiCompatibleProvider::new(crate::ai::provider::OpenAiCompatibleConfig {
            model: model.into(),
            context_window: Some(65536),
            ..Default::default()
        })
        .unwrap()
        .with_output_reserve(output),
        reads: Default::default(),
        hash: crate::storage::knowledge::content_hash(&body),
    };
    // 场景成立的前提：这一轮的提问本身带了一大段粘贴材料，再加三段各 8000
    // 字符就放不进 64K 的输入预算。（汉字系数下调前，光三段正文就超了；下调后
    // 三段正文约 3.2 万估算 token，单独放得下，所以前提里要算上已占用的部分。）
    let limit = crate::ai::budget::input_limit(65536, output).unwrap();
    let question = format!(
        "把长手册读一遍，告诉我要求。下面是我手头的另一份材料，一并参考：{}",
        "这是随提问粘贴进来的材料。".repeat(1200)
    );
    let three_full_reads: String = body.chars().take(24_000).collect();
    let pasted = crate::ai::budget::text_tokens(model, &question);
    let reads = crate::ai::budget::text_tokens(model, &three_full_reads);
    assert!(reads < limit && pasted + reads > limit, "{pasted} {reads}");

    let mut context = vec![ContextMessage::new("user", question)];
    run_agent_loop(
        &provider,
        "test-provider",
        &mut context,
        &ToolRegistry::deferred_runtime(),
        &store,
        &conv,
        chrono::Utc::now(),
    )
    .unwrap();

    let results: Vec<&ContextMessage> = context.iter().filter(|m| m.role == "tool").collect();
    assert_eq!(results.len(), 2, "两次分段读取已覆盖本轮可用预算");
    let read_chars: usize = results
        .iter()
        .filter_map(|message| serde_json::from_str::<Value>(&message.content).ok())
        .map(|value| {
            value["knowledge_candidates"][0]["excerpt"]
                .as_str()
                .map_or(0, |text| text.chars().count())
        })
        .sum();
    // 读到了实质内容，但没有把三段 8000 字符都塞进去。
    assert!((8000..24_000).contains(&read_chars), "{read_chars}");
    // 没有哪段是事后被预算层截断的。
    assert!(results.iter().all(|m| {
        !m.content
            .contains(crate::ai::budget::TOOL_RESULT_HALVED_SUFFIX)
    }));
    // 收尾请求（含三段结果与收尾指令）原样放得下，不需要任何裁剪。
    let (headroom, _) = provider
        .real
        .input_headroom(&context, None)
        .unwrap()
        .unwrap();
    assert!(headroom > 0, "收尾请求超出输入预算");

    drop(store);
    let _ = std::fs::remove_file(path);
}

/// 既当聊天模型又当提取模型：第一轮调用合成工具，之后作答；收到带片段的
/// 子请求时把含「手册要求」的整句逐字摘出。余量由真实的 64K provider 量出。
struct SynthesizingProvider<'a> {
    real: OpenAiCompatibleProvider,
    store: &'a Store,
    chat_requests: std::cell::Cell<usize>,
    extraction_requests: std::cell::Cell<usize>,
}

impl AiProvider for SynthesizingProvider<'_> {
    fn generate_reply_with_tools(
        &self,
        messages: Vec<ContextMessage>,
        _: Option<&[ToolSpec]>,
    ) -> Result<AiReply> {
        if let Some(reply) = crate::knowledge::query_summary::fixture_reply(&messages) {
            assert!(self.store.connection.is_autocommit());
            self.extraction_requests
                .set(self.extraction_requests.get() + 1);
            return Ok(reply);
        }
        let chunks = messages
            .iter()
            .find(|message| message.role == "user" && message.content.contains("<chunk id=\""));
        if let Some(prompt) = chunks {
            // 只读工具：等待子请求期间不持有写事务。
            assert!(self.store.connection.is_autocommit());
            self.extraction_requests
                .set(self.extraction_requests.get() + 1);
            let mut evidence = Vec::new();
            for (id, block) in prompt.content.split("<chunk id=\"").skip(1).enumerate() {
                let body = block.split_once(">\n").unwrap().1;
                let body = body.split("\n</chunk>").next().unwrap();
                for sentence in body.split_inclusive('。') {
                    if sentence.contains("手册要求") {
                        evidence.push(json!({
                            "q":0,"chunk":id,"kind":"limitation","quote":sentence,"note":"写入要求"
                        }));
                    }
                }
            }
            return Ok(AiReply::text(
                json!({
                    "evidence":evidence,
                    "page_summaries":[{
                        "page":"method/manual",
                        "summary":"手册要求写入前开启事务，并逐项核对约束。"
                    }]
                })
                .to_string(),
            ));
        }
        let prompt = messages
            .iter()
            .find(|message| message.role == "user")
            .map(|message| message.content.as_str())
            .unwrap_or_default();
        if prompt.contains("<summary_group>") {
            return Ok(AiReply::text(
                json!({"group_summary":"手册要求先开事务，并核对写入条件。"}).to_string(),
            ));
        }
        if prompt.contains("<root_groups>") {
            return Ok(AiReply::text(
                json!({"root_summary":"手册要求先开事务，并核对写入条件。"}).to_string(),
            ));
        }
        self.chat_requests.set(self.chat_requests.get() + 1);
        if self.chat_requests.get() == 1 {
            return Ok(native_reply(
                "",
                "synthesize_knowledge",
                json!({
                    "question":"长手册对写入有哪些要求","sub_questions":["写入的要求"],
                    "page_slugs":["method/manual"]
                }),
            ));
        }
        Ok(AiReply::text("手册的写入要求见上面的证据。"))
    }

    fn input_headroom(
        &self,
        messages: &[ContextMessage],
        tools: Option<&[ToolSpec]>,
    ) -> Result<Option<(usize, String)>> {
        self.real.input_headroom(messages, tools)
    }
}

#[test]
fn a_fifty_thousand_character_page_is_synthesized_within_the_round_limit_at_64k() {
    let (store, path) = temporary_database();
    let conv = store.create_conversation(Some("test"), None).unwrap();
    // 5040 句、每句 10 个字符；每 700 句放一条要求，共 8 条，都不落在块的重叠区。
    const REQUIREMENT: &str = "手册要求：先开事务。";
    let body: String = (0..5040)
        .map(|index| {
            if index % 700 == 50 {
                REQUIREMENT
            } else {
                "这是一句铺垫的话呀。"
            }
        })
        .collect();
    let at = chrono::Utc::now();
    let event = store
        .insert_event(crate::event::NewEvent {
            raw_text: "手册来源",
            occurred_at: at,
            recorded_at: at,
            source: "capture",
        })
        .unwrap();
    store
        .upsert_wiki_page(
            &crate::storage::WikiPageDraft {
                slug: "method/manual".into(),
                title: "长手册".into(),
                content_md: body.clone(),
                summary: String::new(),
                kind: "method".into(),
                tags: vec![],
                source_event_ids: vec![event],
                source_url: None,
                status: "active".into(),
                reason: "fixture".into(),
            },
            crate::storage::ContentPolicy::Always,
        )
        .unwrap();
    let model = "deepseek-v4-flash";
    let provider = SynthesizingProvider {
        real: OpenAiCompatibleProvider::new(crate::ai::provider::OpenAiCompatibleConfig {
            model: model.into(),
            ..Default::default()
        })
        .unwrap()
        .with_output_reserve(crate::ai::budget::chat_output(model)),
        store: &store,
        chat_requests: Default::default(),
        extraction_requests: Default::default(),
    };
    let mut context = vec![ContextMessage::new("user", "长手册对写入有哪些要求")];
    run_agent_loop(
        &provider,
        "test-provider",
        &mut context,
        &ToolRegistry::deferred_runtime(),
        &store,
        &conv,
        chrono::Utc::now(),
    )
    .unwrap();

    // Two chat requests; bounded chunk and merge requests build a reusable page summary.
    assert_eq!(provider.chat_requests.get(), 2);
    assert!((1..=16).contains(&provider.extraction_requests.get()));
    let result = context
        .iter()
        .find(|message| message.role == "tool")
        .expect("tool result");
    let value: Value = serde_json::from_str(&result.content).unwrap();
    assert_eq!(value["coverage"]["mode"], "summary_first");
    assert_eq!(value["coverage"]["status"], "completed");
    assert_eq!(value["coverage"]["original_read_requests"], 0);
    assert_eq!(value["coverage"]["pages_summarized"], 1);
    assert_eq!(
        value["knowledge_page_summaries"][0]["page_slug"],
        "method/manual"
    );
    assert_eq!(value["evidence"], Value::Null);
    assert!(!result.content.contains(&"这是一句铺垫的话呀。".repeat(100)));
    // 收尾请求原样放得下。
    let (headroom, _) = provider
        .real
        .input_headroom(&context, None)
        .unwrap()
        .unwrap();
    assert!(headroom > 0, "收尾请求超出输入预算");

    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn over_budget_read_batch_resamples_once_with_legal_history_and_keeps_prior_receipt() {
    for native in [true, false] {
        for (prior, repeated) in [(false, true), (false, false), (true, true)] {
            let (store, _path) = temporary_database();
            let conversation = store.create_conversation(None, None).unwrap();
            let batch = |count: usize| {
                let calls: Vec<_> = (0..count)
                    .map(|_| ToolCall::new("list_rules", json!({})))
                    .collect();
                let mut reply = AiReply::text("");
                if native {
                    reply.tool_calls = calls
                } else {
                    reply.content = calls
                        .iter()
                        .map(|_| "[工具调用]{\"name\":\"list_rules\",\"arguments\":{}}")
                        .collect::<Vec<_>>()
                        .join("\n");
                }
                reply
            };
            let mut replies = if prior {
                vec![batch(1), batch(4)]
            } else {
                vec![batch(4), batch(if repeated { 4 } else { 1 })]
            };
            if !repeated {
                replies.push(AiReply::text("已核对可见规则。"))
            }
            let provider = TightProvider {
                inner: RecordingProvider::new(replies),
                headroom: 2048 + 1000,
            };
            let mut context = vec![ContextMessage::new("user", "请检查可用信息")];
            let result = run_agent_loop(
                &provider,
                "fixture",
                &mut context,
                &ToolRegistry::eager(),
                &store,
                &conversation,
                chrono::Utc::now(),
            )
            .unwrap();
            let requests = provider.inner.requests.borrow();
            assert_eq!(requests.len(), if repeated { 2 } else { 3 });
            for (history, _) in requests.iter() {
                crate::ai::budget::validate_context_exchanges(history).unwrap();
            }
            assert_eq!(
                store
                    .connection
                    .query_row("SELECT count(*) FROM chat_tool_exchanges", [], |r| r
                        .get::<_, i64>(0))
                    .unwrap(),
                usize::from(prior || !repeated) as i64
            );
            if repeated {
                assert!(result.content.contains("list_rules"));
                assert_eq!(result.content.contains("回执"), prior);
            }
        }
    }
}

#[test]
fn serialized_incident_shape_compares_old_shared_quota_and_new_default_window() {
    use crate::ai::provider::OpenAiCompatibleConfig;
    let model = "deepseek-v4.1-flash";
    let meter = |window| {
        OpenAiCompatibleProvider::new(OpenAiCompatibleConfig {
            model: model.into(),
            context_window: Some(window),
            max_tokens: Some(8192),
            ..Default::default()
        })
        .unwrap()
    };
    let registry = ToolRegistry::eager();
    let specs = registry.provider_specs();
    let calls = vec![
        ToolCall::new("list_rules", json!({})),
        ToolCall::new("synthesize_knowledge", json!({"question":"约束"})),
    ];
    let context = |fill| {
        let mut wire = vec![
            ContextMessage::new("system", "字".repeat(fill)),
            ContextMessage::new("user", "核对当前依据"),
            ContextMessage::assistant_with_tool_calls(String::new(), calls.clone(), None),
        ];
        wire.extend(
            calls
                .iter()
                .map(|c| ContextMessage::tool_result(c.id.clone(), String::new())),
        );
        wire
    };
    let old = meter(32768);
    let mut low = 0;
    let mut high = 50000;
    while low < high {
        let mid = (low + high) / 2;
        if old
            .input_headroom(&context(mid), Some(&specs))
            .unwrap()
            .unwrap()
            .0
            > 2048 + 2521
        {
            low = mid + 1
        } else {
            high = mid
        }
    }
    let wire = context(low);
    let old_room = old.input_headroom(&wire, Some(&specs)).unwrap().unwrap().0 - 2048;
    assert_eq!(old_room / 2, 1260);
    let new_window = crate::ai::capacity::RequestCapacity::resolve(model, None, None)
        .unwrap()
        .window;
    let new = meter(new_window as u32);
    let new_room = new.input_headroom(&wire, Some(&specs)).unwrap().unwrap().0 - 2048;
    assert!(new_room > old_room);
    let old_report = old
        .request_budget_report(&wire, Some(&specs))
        .unwrap()
        .unwrap();
    println!(
        "shared incident fixture: input={}, limit={:?}, reserve={}, calls=2, old_room={old_room}, old_per_call={}, new_window={new_window}, new_room={new_room}",
        old_report.input_tokens_before,
        old_report.input_limit,
        old_report.output_reserve,
        old_room / 2
    );
}
