use super::super::super::*;
use super::protocol_http_fixture;
use super::*;

#[test]
fn semantic_evidence_gap_reads_one_original_batch_and_preserves_unresolved_status() {
    for found in [true, false] {
        struct GapReader {
            main: std::cell::Cell<usize>,
            reviews: std::cell::Cell<usize>,
            found: bool,
        }
        impl crate::ai::provider::AiProvider for GapReader {
            fn generate_reply_with_tools(
                &self,
                messages: Vec<ContextMessage>,
                _: Option<&[crate::ai::tool::ToolSpec]>,
            ) -> anyhow::Result<crate::ai::provider::AiReply> {
                if let Some(mut reply) = crate::knowledge::answer_check::fixture_reply(&messages) {
                    self.reviews.set(self.reviews.get() + 1);
                    if self.reviews.get() == 1 {
                        let mut review: Value = serde_json::from_str(&reply.content)?;
                        review["decision"] = "insufficient".into();
                        review["requirements_addressed"] = false.into();
                        review["issues"] = json!([{"kind":"missing_evidence","source_slugs":review["checked_source_slugs"],
                            "explanation":if self.found {"回看周期"} else {"不存在的核对词"}}]);
                        reply.content = review.to_string();
                    }
                    return Ok(reply);
                }
                if let Some(mut reply) = crate::knowledge::query_summary::fixture_reply(&messages) {
                    let mut summary: Value = serde_json::from_str(&reply.content)?;
                    summary["core"] = "小红书运营：记录收藏并复盘内容。".into();
                    summary["steps"] = json!(["记录收藏并复盘内容"]);
                    reply.content = summary.to_string();
                    return Ok(reply);
                }
                self.main.set(self.main.get() + 1);
                if self.main.get() == 1 {
                    return Ok(crate::ai::provider::AiReply::text("查看知识库资料。"));
                }
                if self.main.get() == 2 {
                    return Ok(crate::ai::provider::AiReply::text(
                        "基于生成摘要：记录收藏并复盘内容，具体回看周期尚需核验。",
                    ));
                }
                assert_eq!(
                    self.main.get(),
                    3,
                    "only one automatic gap-read batch is allowed"
                );
                let receipt = messages
                    .iter()
                    .filter_map(|message| {
                        message.content.find('{').and_then(|start| {
                            serde_json::from_str::<Value>(&message.content[start..]).ok()
                        })
                    })
                    .find(|value| {
                        value["verification_excerpts"]
                            .as_array()
                            .is_some_and(|items| !items.is_empty())
                            || value["coverage"]["incomplete"]
                                .as_array()
                                .is_some_and(|items| {
                                    items.iter().any(|item| {
                                        item["reason"] == "verification_location_not_found"
                                    })
                                })
                    })
                    .expect("actual verify receipt reaches the next answer request");
                if self.found {
                    let excerpts = receipt["verification_excerpts"].as_array().unwrap();
                    assert_eq!(excerpts.len(), 1);
                    assert!(
                        excerpts[0]["text"]
                            .as_str()
                            .unwrap()
                            .contains("回看周期为13天")
                    );
                    assert!(excerpts[0]["start"].as_u64().unwrap() > 0);
                    assert_eq!(excerpts[0]["kind"], "verbatim_original");
                    Ok(crate::ai::provider::AiReply::text(
                        "生成摘要建议记录收藏并复盘；本次补读原文核对到该作者的回看周期为13天，属于该来源的具体做法。",
                    ))
                } else {
                    assert_eq!(receipt["coverage"]["status"], "partial");
                    Ok(crate::ai::provider::AiReply::text(
                        "生成摘要建议记录收藏并复盘。指定细节仍未找到对应原文范围，核验未完成。",
                    ))
                }
            }
        }
        let (store, _path) = temporary_database();
        crate::wiki::save_text_page(
            &format!(
                "小红书账号运营：记录收藏并复盘。{}回看周期为13天。{}",
                "记录内容。".repeat(240),
                "继续复盘。".repeat(240)
            ),
            Some("小红书回看周期资料"),
            &[],
            &store,
        )
        .unwrap();
        let conversation = store.create_conversation(None, None).unwrap();
        let question = "总结知识库中的小红书运营方法，并核对作者的回看周期。";
        store
            .send_message(&conversation, "user", question, None)
            .unwrap();
        let mut context = vec![ContextMessage::new("user", question)];
        let provider = GapReader {
            main: std::cell::Cell::new(0),
            reviews: std::cell::Cell::new(0),
            found,
        };
        let outcome = run_agent_loop(
            &provider,
            "fixture",
            &mut context,
            &ToolRegistry::deferred_runtime(),
            &store,
            &conversation,
            chrono::Utc::now(),
        )
        .unwrap();
        assert_eq!(provider.main.get(), 3);
        assert_eq!(provider.reviews.get(), 2);
        assert_eq!(outcome.rounds_used, 3);
        let payload:String=store.connection.query_row("SELECT payload FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query'",[],|row|row.get(0)).unwrap();
        let task: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(
            task["status"],
            if found { "completed" } else { "partial" },
            "{task}"
        );
        assert_eq!(
            task["requests"], 6,
            "three answers, two reviews, one summary; local range read adds no provider call"
        );
        assert!(
            outcome
                .content
                .contains(if found { "13天" } else { "核验未完成" })
        );
    }
}

#[test]
fn tutorial_answer_consumes_a_budgeted_summary_tree_and_all_source_conditions() {
    struct TreeConsumer(std::cell::Cell<usize>);
    impl crate::ai::provider::AiProvider for TreeConsumer {
        fn input_headroom(
            &self,
            _: &[ContextMessage],
            _: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> anyhow::Result<Option<(usize, String)>> {
            Ok(Some((8000, "gpt-4o".into())))
        }
        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            _: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> anyhow::Result<crate::ai::provider::AiReply> {
            if let Some(reply) = crate::knowledge::answer_check::fixture_reply(&messages) {
                return Ok(reply);
            }
            if let Some(reply) = crate::knowledge::summary_tree::fixture_reply(&messages) {
                return Ok(reply);
            }
            if let Some(mut reply) = crate::knowledge::query_summary::fixture_reply(&messages) {
                let mut summary: Value = serde_json::from_str(&reply.content)?;
                summary["core"] = "明确受众、围绕具体问题选题并发布，再复盘收藏和关注。"
                    .repeat(45)
                    .chars()
                    .take(1200)
                    .collect::<String>()
                    .into();
                summary["conditions"] = json!(["受众已验证"]);
                summary["limitations"] = json!(["禁止刷粉"]);
                reply.content = summary.to_string();
                return Ok(reply);
            }
            self.0.set(self.0.get() + 1);
            if self.0.get() == 1 {
                return Ok(crate::ai::provider::AiReply::text("我先检查资料。"));
            }
            let receipt = messages
                .iter()
                .filter_map(|message| {
                    message.content.find('{').and_then(|start| {
                        serde_json::from_str::<Value>(&message.content[start..]).ok()
                    })
                })
                .find(|value| value.get("knowledge_summary_tree").is_some())
                .expect("actual bounded tree must reach the answer request");
            assert_eq!(receipt["knowledge_candidates"].as_array().unwrap().len(), 6);
            assert_eq!(
                receipt["knowledge_summary_tree"]["source_slugs"]
                    .as_array()
                    .unwrap()
                    .len(),
                6
            );
            assert_eq!(receipt["knowledge_page_summaries"], json!([]));
            assert_eq!(receipt["coverage"]["original_read_requests"], 0);
            assert!(
                receipt["knowledge_summary_constraints"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item["text"] == "禁止刷粉"
                        && item["source_slugs"].as_array().unwrap().len() == 6)
            );
            Ok(crate::ai::provider::AiReply::text(
                "小红书账号运营教程：先验证受众，围绕具体问题选题并发布，再复盘收藏和关注。适用条件是受众已验证，禁止刷粉；这是根据入选资料生成摘要综合的方法。",
            ))
        }
    }
    let (store, _path) = temporary_database();
    for index in 0..6 {
        crate::wiki::save_text_page(
            &format!("小红书运营第{index}篇：先验证受众，选择具体问题，发布并复盘。"),
            Some(&format!("小红书运营来源{index}")),
            &[],
            &store,
        )
        .unwrap();
    }
    let conversation = store.create_conversation(None, None).unwrap();
    let question =
        "你看看现在知识库中关于小红书的信息，我希望你给我出一个如何运营小红书账号的规范或者教程";
    store
        .send_message(&conversation, "user", question, None)
        .unwrap();
    let mut context = vec![ContextMessage::new("user", question)];
    let provider = TreeConsumer(std::cell::Cell::new(0));
    let outcome = run_agent_loop(
        &provider,
        "fixture",
        &mut context,
        &ToolRegistry::deferred_runtime(),
        &store,
        &conversation,
        chrono::Utc::now(),
    )
    .unwrap();
    assert!(outcome.content.contains("教程"));
    assert!(outcome.content.contains("禁止刷粉"));
    assert!(outcome.content.contains("资料中的适用条件与限制"));
    let payload: String = store
        .connection
        .query_row(
            "SELECT payload FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let task: Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(task["status"], "completed");
    assert!(
        task["provider_attempts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|attempt| attempt["phase"] == "reducing_query_summaries")
    );
    assert_eq!(task["consumed_sources"].as_array().unwrap().len(), 6);
}

#[test]
fn original_xiaohongshu_tutorial_request_discovers_sources_and_supplies_constraints() {
    struct Tutorial(std::cell::Cell<usize>);
    impl crate::ai::provider::AiProvider for Tutorial {
        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            _: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> anyhow::Result<crate::ai::provider::AiReply> {
            if let Some(reply) = crate::knowledge::answer_check::fixture_reply(&messages) {
                return Ok(reply);
            }
            if let Some(mut reply) = crate::knowledge::query_summary::fixture_reply(&messages) {
                let mut value: Value = serde_json::from_str(&reply.content).unwrap();
                value["conditions"] = json!(["账号受众已经验证", "连续记录7天数据"]);
                value["limitations"] = json!(["禁止刷粉"]);
                reply.content = value.to_string();
                return Ok(reply);
            }
            self.0.set(self.0.get() + 1);
            if self.0.get() == 1 {
                return Ok(crate::ai::provider::AiReply::text("我先查看资料。"));
            }
            let receipt = messages
                .iter()
                .filter_map(|message| {
                    message.content.find('{').and_then(|start| {
                        serde_json::from_str::<Value>(&message.content[start..]).ok()
                    })
                })
                .find(|value| value.get("knowledge_page_summaries").is_some())
                .expect("tutorial must receive actual summaries");
            assert!(
                receipt["coverage"]["pages_summarized"].as_u64().unwrap() >= 6,
                "all six seeded relevant pages must reach the answer"
            );
            assert_eq!(receipt["coverage"]["original_read_requests"], 0);
            assert!(
                receipt["knowledge_page_summaries"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|page| page["source_title"] != "抖音运营干扰资料")
            );
            Ok(crate::ai::provider::AiReply::text(
                "小红书账号运营教程\n1. 先明确并验证账号受众。\n2. 围绕具体问题选题，发布内容。\n3. 连续记录7天数据，复盘收藏与关注。\n规范：禁止刷粉；账号受众已经验证才适用。依据为知识库相关资料的生成摘要，个案不能保证涨粉。",
            ))
        }
    }
    let (store, _path) = temporary_database();
    let mut expected = Vec::new();
    for index in 0..6 {
        let page = crate::wiki::save_text_page(&format!("第{index}篇小红书运营：明确受众并验证，围绕具体问题选题、发布内容，连续记录7天数据，复盘收藏与关注；禁止刷粉。"), Some(&format!("小红书账号运营资料第{index}篇")), &[], &store).unwrap();
        expected.push(page.slug);
    }
    crate::wiki::save_text_page(
        "视频投流与直播转化。",
        Some("抖音运营干扰资料"),
        &[],
        &store,
    )
    .unwrap();
    let conversation = store.create_conversation(None, None).unwrap();
    let question =
        "你看看现在知识库中关于小红书的信息，我希望你给我出一个如何运营小红书账号的规范或者教程";
    store
        .send_message(&conversation, "user", question, None)
        .unwrap();
    let mut context = vec![ContextMessage::new("user", question)];
    let provider = Tutorial(std::cell::Cell::new(0));
    let outcome = run_agent_loop(
        &provider,
        "fixture",
        &mut context,
        &ToolRegistry::deferred_runtime(),
        &store,
        &conversation,
        chrono::Utc::now(),
    )
    .unwrap();
    assert!(outcome.content.contains("教程"));
    assert!(outcome.content.contains("禁止刷粉"));
    let payload: String = store
        .connection
        .query_row(
            "SELECT payload FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let task: Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(task["original_question"], question);
    let pages = task["pages"].as_array().unwrap();
    for slug in expected {
        assert!(
            pages.iter().any(|page| page["page_slug"] == slug),
            "missing relevant page {slug}"
        );
    }
}

#[test]
fn exhausted_knowledge_task_never_enters_provider_or_protocol_fallback() {
    struct NeverCalled;
    impl crate::ai::provider::AiProvider for NeverCalled {
        fn generate_reply_with_tools(
            &self,
            _: Vec<ContextMessage>,
            _: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> anyhow::Result<crate::ai::provider::AiReply> {
            panic!("task allowance must reject before provider entry")
        }
    }
    let (store, _path) = temporary_database();
    let conversation = store.create_conversation(None, None).unwrap();
    let question = "总结知识库运营方法";
    store
        .send_message(&conversation, "user", question, None)
        .unwrap();
    let _task = crate::knowledge::query_summary::Allowance::for_query(
        &store,
        &conversation,
        question,
        "summary",
        &[],
    )
    .unwrap();
    store.connection.execute("UPDATE knowledge_synthesis_checkpoints SET payload=json_set(payload,'$.requests',64) WHERE node_type='knowledge-query'", []).unwrap();
    let mut context = vec![ContextMessage::new("user", question)];
    let result = run_agent_loop(
        &NeverCalled,
        "fixture",
        &mut context,
        &ToolRegistry::deferred_runtime(),
        &store,
        &conversation,
        chrono::Utc::now(),
    )
    .unwrap();
    assert_eq!(result.rounds_used, 1);
    assert!(
        !context
            .iter()
            .any(|message| message.content.contains("改用文本工具协议"))
    );
    assert!(result.content.contains("尚未完成") || result.content.contains("incomplete"));
    let payload: String = store
        .connection
        .query_row(
            "SELECT payload FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let state: Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(state["unfinished_reason"], "task_budget_exhausted");
    assert_eq!(state["requests"], 64);
}

#[test]
fn invalid_external_reference_gets_one_repair_using_current_source_set() {
    struct LinkRepair(std::cell::Cell<usize>);
    impl crate::ai::provider::AiProvider for LinkRepair {
        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            _: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> anyhow::Result<crate::ai::provider::AiReply> {
            if let Some(reply) = crate::knowledge::answer_check::fixture_reply(&messages) {
                return Ok(reply);
            }
            if let Some(reply) = crate::knowledge::query_summary::fixture_reply(&messages) {
                return Ok(reply);
            }
            self.0.set(self.0.get() + 1);
            if self.0.get() <= 2 {
                return Ok(crate::ai::provider::AiReply::text(
                    "先验证受众，再复盘。[资料](https://example.com/old-invalid)",
                ));
            }
            assert!(
                messages
                    .iter()
                    .any(|message| message.content.contains("allowed_source_links"))
            );
            assert!(
                messages
                    .iter()
                    .any(|message| message.content.contains("invalid_source_links"))
            );
            Ok(crate::ai::provider::AiReply::text(
                "按《运营资料》总结：先验证受众，再复盘。",
            ))
        }
    }
    let (store, _path) = temporary_database();
    crate::wiki::save_text_page(
        "运营方法：先验证受众，再复盘。",
        Some("运营资料"),
        &[],
        &store,
    )
    .unwrap();
    let conversation = store.create_conversation(None, None).unwrap();
    let provider = LinkRepair(std::cell::Cell::new(0));
    let mut context = vec![ContextMessage::new("user", "总结知识库运营方法")];
    let outcome = run_agent_loop(
        &provider,
        "fixture",
        &mut context,
        &ToolRegistry::deferred_runtime(),
        &store,
        &conversation,
        chrono::Utc::now(),
    )
    .unwrap();
    assert_eq!(provider.0.get(), 3);
    assert!(!outcome.content.contains("old-invalid"));
    assert!(outcome.content.contains("复盘"));
    let requests: i64 = store.connection.query_row("SELECT json_extract(payload,'$.requests') FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query'", [], |row| row.get(0)).unwrap();
    assert_eq!(requests, 6);
}

#[test]
fn knowledge_task_progresses_past_four_actions_with_search_rewrite() {
    struct MultiStep(std::cell::Cell<usize>);
    impl crate::ai::provider::AiProvider for MultiStep {
        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            _: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> anyhow::Result<crate::ai::provider::AiReply> {
            if let Some(reply) = crate::knowledge::answer_check::fixture_reply(&messages) {
                return Ok(reply);
            }
            if let Some(reply) = crate::knowledge::query_summary::fixture_reply(&messages) {
                return Ok(reply);
            }
            let round = self.0.get();
            self.0.set(round + 1);
            let mut reply = crate::ai::provider::AiReply::text(
                "基于资料总结：先验证受众，再发布内容并复盘。仅限经过验证的账号，禁止刷粉。",
            );
            let calls = match round {
                0 => vec![
                    (
                        "search_knowledge_base",
                        json!({"query":"尚未匹配的增长术语"}),
                    ),
                    ("list_wiki_pages", json!({"offset":0,"limit":1})),
                ],
                1 => vec![
                    ("search_knowledge_base", json!({"query":"运营 受众 复盘"})),
                    ("list_wiki_pages", json!({"offset":1,"limit":1})),
                ],
                2 => vec![("list_wiki_pages", json!({"offset":2,"limit":1}))],
                _ => vec![],
            };
            if !calls.is_empty() {
                reply.content.clear();
                reply.tool_calls = calls
                    .into_iter()
                    .map(|(name, arguments)| crate::ai::tool::ToolCall::new(name, arguments))
                    .collect();
            }
            Ok(reply)
        }
    }
    let (store, _path) = temporary_database();
    for index in 0..4 {
        crate::wiki::save_text_page(
            &format!(
                "运营资料{index}：先验证受众，再发布内容并复盘。仅限经过验证的账号，禁止刷粉。"
            ),
            Some(&format!("运营资料{index}")),
            &[],
            &store,
        )
        .unwrap();
    }
    let conversation = store.create_conversation(None, None).unwrap();
    let provider = MultiStep(std::cell::Cell::new(0));
    let mut context = vec![ContextMessage::new("user", "总结知识库里的运营方法")];
    let outcome = run_agent_loop(
        &provider,
        "fixture",
        &mut context,
        &ToolRegistry::deferred_runtime(),
        &store,
        &conversation,
        chrono::Utc::now(),
    )
    .unwrap();
    assert!(outcome.rounds_used >= 4);
    assert!(outcome.content.contains("复盘"));
    assert!(outcome.content.contains("禁止刷粉"));
    let tool_results = context
        .iter()
        .filter(|message| message.role == "tool")
        .count();
    assert_eq!(tool_results, 5);
    assert!(
        context
            .iter()
            .any(|message| message.content.contains("knowledge_page_summaries"))
    );
}

#[test]
fn failed_constraint_repair_does_not_publish_generic_draft() {
    struct Unrepairable(std::cell::Cell<usize>);
    impl crate::ai::provider::AiProvider for Unrepairable {
        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            _: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> anyhow::Result<crate::ai::provider::AiReply> {
            if let Some(reply) = crate::knowledge::answer_check::fixture_reply(&messages) {
                return Ok(reply);
            }
            if let Some(mut reply) = crate::knowledge::query_summary::fixture_reply(&messages) {
                let mut summary: Value = serde_json::from_str(&reply.content).unwrap();
                summary["limitations"] = json!(["仅限周末发布"]);
                reply.content = summary.to_string();
                return Ok(reply);
            }
            self.0.set(self.0.get() + 1);
            Ok(crate::ai::provider::AiReply::text(
                "使用热门标签并合作推广。",
            ))
        }
    }
    let (store, _path) = temporary_database();
    crate::wiki::save_text_page("运营方法：仅限周末发布。", Some("运营限制"), &[], &store).unwrap();
    let conversation = store.create_conversation(None, None).unwrap();
    let provider = Unrepairable(std::cell::Cell::new(0));
    let mut context = vec![ContextMessage::new("user", "总结知识库运营方法")];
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
    assert_eq!(provider.0.get(), 3, "only one evidence repair");
    assert!(
        !result.content.contains("合作推广"),
        "unverified draft must not escape"
    );
    assert!(
        context
            .iter()
            .any(|message| message.role == "assistant" && message.content.contains("合作推广")),
        "rejected draft remains inspectable in private turn context"
    );
    assert!(
        context
            .iter()
            .any(|message| message.content.contains("knowledge_answer_validation"))
    );
    assert!(!result.content.contains("继续"));
    assert!(!result.content.contains("换个问法"));
    assert!(result.content.contains("尚未完成") || result.content.contains("incomplete"));
    let payload: String = store
        .connection
        .query_row(
            "SELECT payload FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let task: Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(task["status"], "partial");
    assert_eq!(
        task["unfinished_reason"],
        "semantic_answer_rejected_after_repair"
    );
    assert_eq!(task["next_step"], "retry_grounded_answer");
}

#[test]
fn generic_answer_gets_one_budgeted_constraint_repair() {
    struct RepairProvider(std::cell::Cell<usize>);
    impl crate::ai::provider::AiProvider for RepairProvider {
        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            _: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> anyhow::Result<crate::ai::provider::AiReply> {
            if let Some(reply) = crate::knowledge::answer_check::fixture_reply(&messages) {
                return Ok(reply);
            }
            if messages
                .iter()
                .any(|message| message.content.contains("<page_summary_input>"))
            {
                let mut reply = crate::knowledge::query_summary::fixture_reply(&messages).unwrap();
                let mut summary: Value = serde_json::from_str(&reply.content).unwrap();
                summary["conditions"] = json!(["连续记录7天数据"]);
                summary["limitations"] = json!(["禁止刷粉"]);
                reply.content = summary.to_string();
                return Ok(reply);
            }
            self.0.set(self.0.get() + 1);
            if self.0.get() <= 2 {
                return Ok(crate::ai::provider::AiReply::text(
                    "建议合作推广并使用热门标签。",
                ));
            }
            assert!(
                messages
                    .iter()
                    .any(|message| message.content.contains("source_constraints_to_preserve"))
            );
            assert!(
                !messages
                    .iter()
                    .any(|message| message.content.contains("UNRELATED_OLD_CHAT"))
            );
            assert!(
                messages
                    .iter()
                    .any(|message| message.content.contains("CURRENT_SYSTEM_CONSTRAINT"))
            );
            assert!(
                messages.iter().any(
                    |message| message.role == "user" && message.content == "总结知识库运营方法"
                )
            );
            assert!(
                messages
                    .iter()
                    .any(|message| message.content.contains("knowledge_page_summaries"))
            );
            Ok(crate::ai::provider::AiReply::text(
                "按来源资料，连续记录7天数据，禁止刷粉；运营效果不能从个案保证。",
            ))
        }
    }
    let (store, _path) = temporary_database();
    crate::wiki::save_text_page(
        "运营方法：连续记录7天数据，禁止刷粉。",
        Some("运营条件资料"),
        &[],
        &store,
    )
    .unwrap();
    let conversation = store.create_conversation(None, None).unwrap();
    let provider = RepairProvider(std::cell::Cell::new(0));
    let mut context = vec![
        ContextMessage::new("system", "CURRENT_SYSTEM_CONSTRAINT：只回答，不执行写入。"),
        ContextMessage::new("user", "UNRELATED_OLD_CHAT"),
        ContextMessage::new("assistant", "旧话题已结束。"),
        ContextMessage::new("user", "总结知识库运营方法"),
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
    assert_eq!(provider.0.get(), 3);
    assert!(result.content.contains("7天"));
    assert!(result.content.contains("禁止刷粉"));
    let count: i64 = store.connection.query_row("SELECT json_extract(payload,'$.requests') FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query'", [], |row| row.get(0)).unwrap();
    assert_eq!(
        count, 6,
        "three main requests, one summary generation and two answer reviews"
    );
}

#[test]
fn corrected_title_is_summarized_under_original_task_allowance() {
    struct SummaryConsumer(std::cell::Cell<usize>);
    impl crate::ai::provider::AiProvider for SummaryConsumer {
        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            _: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> anyhow::Result<crate::ai::provider::AiReply> {
            if let Some(reply) = crate::knowledge::answer_check::fixture_reply(&messages) {
                return Ok(reply);
            }
            if let Some(reply) = crate::knowledge::query_summary::fixture_reply(&messages) {
                return Ok(reply);
            }
            self.0.set(self.0.get() + 1);
            if self.0.get() == 1 {
                return Ok(crate::ai::provider::AiReply::text("我会继续检查。"));
            }
            assert!(
                messages.iter().any(
                    |message| message.content.contains("knowledge_page_summaries")
                        && message.content.contains("只能使用经过授权的图片")
                ),
                "corrected source must reach the answer request"
            );
            Ok(crate::ai::provider::AiReply::text(
                "新增资料要求只能使用经过授权的图片；结合原总结，发布前应检查素材授权。",
            ))
        }
    }
    let (store, _path) = temporary_database();
    crate::wiki::save_text_page(
        "只能使用经过授权的图片。",
        Some("素材授权清单第二篇"),
        &[],
        &store,
    )
    .unwrap();
    let conversation = store.create_conversation(None, None).unwrap();
    let original = "总结知识库里的小红书运营方法";
    let correction = "你漏了《素材授权清单第二篇》，这篇也是相关的";
    for (role, text) in [
        ("user", original),
        ("assistant", "只找到部分目录，尚未完成。"),
        ("user", correction),
    ] {
        store.send_message(&conversation, role, text, None).unwrap();
    }
    let prior = crate::knowledge::query_summary::Allowance::for_query(
        &store,
        &conversation,
        original,
        "summary",
        &[],
    )
    .unwrap();
    drop(prior);
    store.connection.execute("UPDATE knowledge_synthesis_checkpoints SET payload=json_set(payload,'$.requests',7) WHERE node_type='knowledge-query'", []).unwrap();
    let mut context = vec![ContextMessage::new("user", correction)];
    let result = run_agent_loop(
        &SummaryConsumer(std::cell::Cell::new(0)),
        "fixture",
        &mut context,
        &ToolRegistry::deferred_runtime(),
        &store,
        &conversation,
        chrono::Utc::now(),
    )
    .unwrap();
    assert!(result.content.contains("授权"));
    let payload: String = store
        .connection
        .query_row(
            "SELECT payload FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let task: Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(task["original_question"], original);
    assert!(task["requests"].as_u64().unwrap() > 7);
    assert_eq!(task["pages"].as_array().unwrap().len(), 1);
    assert_eq!(task["pages"][0]["summary_state"], "ready");
    assert_eq!(task["consumed_sources"].as_array().unwrap().len(), 1);
    assert_eq!(task["answer_validation"], "model_review_passed");
}

#[test]
fn repeated_library_search_stops_without_claiming_task_completion() {
    struct RepeatingSearch(std::cell::Cell<usize>);
    impl crate::ai::provider::AiProvider for RepeatingSearch {
        fn generate_reply_with_tools(
            &self,
            _: Vec<ContextMessage>,
            tools: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> anyhow::Result<crate::ai::provider::AiReply> {
            self.0.set(self.0.get() + 1);
            let mut reply = crate::ai::provider::AiReply::text("资料不足，当前总结尚未完成。");
            if tools.is_some() {
                reply.content.clear();
                reply.tool_calls.push(crate::ai::tool::ToolCall::new(
                    "search_knowledge_base",
                    json!({"query":"不存在的运营资料"}),
                ));
            }
            Ok(reply)
        }
    }
    let (store, _path) = temporary_database();
    let conversation = store.create_conversation(None, None).unwrap();
    let provider = RepeatingSearch(std::cell::Cell::new(0));
    let mut context = vec![ContextMessage::new("user", "总结知识库中的运营方法")];
    let outcome = run_agent_loop(
        &provider,
        "fixture",
        &mut context,
        &ToolRegistry::deferred_runtime(),
        &store,
        &conversation,
        chrono::Utc::now(),
    )
    .unwrap();
    assert!(
        provider.0.get() < 8,
        "repeating search must stop before the round ceiling"
    );
    assert!(outcome.content.contains("尚未完成"));
    let payload: String = store
        .connection
        .query_row(
            "SELECT payload FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let task: Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(task["status"], "partial");
    assert_eq!(task["unfinished_reason"], "no_new_successful_evidence");
    assert!(task["rounds_without_progress"].as_u64().unwrap() >= 2);
}

#[test]
fn knowledge_search_and_four_long_pages_finish_in_a_crowded_32k_conversation() {
    use std::io::{BufRead, Read, Write};
    let (store, path) = temporary_database();
    let mut slugs = Vec::new();
    let mut tails = Vec::new();
    for index in 0..4 {
        let tail = format!("第{index}篇尾部限制：仅限经过验证的账号，禁止刷粉。");
        let body = format!(
            "{}{}",
            "小红书选题需要同行验证，涨粉依靠内容与复盘。".repeat(650),
            tail
        );
        let page = crate::wiki::save_text_page(
            &body,
            Some(&format!("小红书运营涨粉攻略第{index}篇")),
            &[],
            &store,
        )
        .unwrap();
        slugs.push(page.slug);
        tails.push(tail);
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let server_slugs = slugs.clone();
    let server = std::thread::spawn(move || {
        let mut requests = Vec::new();
        let mut chat_round = 0;
        for _ in 0..40 {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            std::time::Instant::now() < deadline,
                            "missing synthesis HTTP request"
                        );
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(20)))
                .unwrap();
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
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
            assert!(
                crate::ai::budget::input_tokens("glm-5.3-flash", &request)
                    <= crate::ai::budget::input_limit(32768, 8192).unwrap()
            );
            let prompt = request["messages"]
                .as_array()
                .unwrap()
                .iter()
                .rev()
                .find(|message| message["role"] == "user")
                .unwrap()["content"]
                .as_str()
                .unwrap();
            let checking = prompt.starts_with("<knowledge_answer_check>");
            let content = if checking {
                let input: Value = serde_json::from_str(
                    prompt
                        .strip_prefix("<knowledge_answer_check>")
                        .unwrap()
                        .strip_suffix("</knowledge_answer_check>")
                        .unwrap(),
                )
                .unwrap();
                json!({"decision":"pass","checked_source_slugs":server_slugs,"requirements_addressed":true,
                    "statement_checks":input["body_statements"].as_array().unwrap().iter().map(|item|json!({
                        "statement_id":item["statement_id"],"status":"not_a_claim","scope":"organization","source_slugs":[],"evidence_ids":[],"explanation":"protocol fixture"})).collect::<Vec<_>>(),
                    "constraint_checks":input["constraints"].as_array().unwrap().iter().map(|item|json!({
                        "constraint_id":item["constraint_id"],"constraint_text":item["text"],"status":"covered","answer_quote":input["answer"].as_str().unwrap().chars().take(100).collect::<String>(),"explanation":"fixture"})).collect::<Vec<_>>(),
                    "issues":[]}).to_string()
            } else if let Some(raw) = prompt
                .strip_prefix("<page_summary_input>")
                .and_then(|text| text.strip_suffix("</page_summary_input>"))
            {
                let input: Value = serde_json::from_str(raw).unwrap();
                if let Some(parts) = input.as_array() {
                    let locations = parts
                        .iter()
                        .flat_map(|part| part["locations"].as_array().unwrap().clone())
                        .collect::<Vec<_>>();
                    let tail = parts
                        .iter()
                        .any(|part| part["core"].as_str().unwrap().contains("禁止刷粉"));
                    json!({"core":if tail {"选题需要同行验证，涨粉依靠内容与复盘；仅限经过验证的账号，禁止刷粉。"} else {"选题需要同行验证，涨粉依靠内容与复盘。"},
                        "steps":["验证选题","发布与复盘"],"conditions":[],"limitations":[],"disagreements":[],"locations":locations}).to_string()
                } else {
                    let text = input["text"].as_str().unwrap();
                    let start = input["start"].as_u64().unwrap();
                    let quote: String = text.chars().take(20).collect();
                    json!({"core":text.chars().rev().take(100).collect::<String>().chars().rev().collect::<String>(),
                        "steps":["验证选题","发布与复盘"],"conditions":[],"limitations":[],"disagreements":[],
                        "locations":[{"start":start,"end":start+quote.chars().count() as u64,"quote":quote}],
                        "constraint_renderings":crate::knowledge::query_summary::fixture_constraints(&input)}).to_string()
                }
            } else if prompt.contains("<chunk id=\"") {
                json!({"page_summaries":server_slugs.iter().map(|slug| json!({
                    "page":slug,"summary":"选题需要同行验证，涨粉依靠内容与复盘；仅限经过验证的账号，禁止刷粉。"
                })).collect::<Vec<_>>()}).to_string()
            } else if prompt.contains("<summary_group>") {
                json!({"group_summary":"多篇共同强调同行验证、内容复盘及禁止刷粉，账号适用条件必须核对。"}).to_string()
            } else if prompt.contains("<root_groups>") {
                json!({"root_summary":"四篇共同方法：先验证选题，再发布并复盘内容；仅限经过验证的账号，禁止刷粉。"}).to_string()
            } else {
                chat_round += 1;
                String::new()
            };
            let message = if !content.is_empty() {
                json!({"content":content})
            } else if chat_round == 1 {
                json!({"content":"","tool_calls":[
                    {"id":"search-call","type":"function","function":{"name":"search_knowledge_base","arguments":"{\"query\":\"小红书 运营 涨粉\"}"}},
                    {"id":"list-call","type":"function","function":{"name":"list_wiki_pages","arguments":"{}"}}
                ]})
            } else {
                let result = request["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .rev()
                    .filter_map(|message| message["content"].as_str())
                    .find_map(|content| {
                        content
                            .find('{')
                            .and_then(|start| serde_json::from_str::<Value>(&content[start..]).ok())
                            .filter(|value| value.get("knowledge_page_summaries").is_some())
                    })
                    .expect("automatic summary receipt must reach answer request");
                assert_eq!(result["coverage"]["pages_summarized"], 4);
                assert_eq!(result["coverage"]["status"], "completed");
                assert_eq!(result["coverage"]["original_read_requests"], 0);
                for page in result["knowledge_page_summaries"].as_array().unwrap() {
                    assert!(
                        page["summary"]["core"]
                            .as_str()
                            .unwrap()
                            .contains("禁止刷粉")
                    );
                }
                json!({"content":"基于四篇已生成摘要归纳：先验证选题，再发布并复盘；核对账号适用条件，禁止刷粉。"})
            };
            let done = checking;
            requests.push(request);
            let finish_reason = if message.get("tool_calls").is_some() {
                "tool_calls"
            } else {
                "stop"
            };
            let response =
                json!({"choices":[{"message":message,"finish_reason":finish_reason}]}).to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len()).unwrap();
            if done {
                return requests;
            }
        }
        panic!("synthesis exceeded request bound");
    });
    let provider = OpenAiCompatibleProvider::new(crate::ai::provider::OpenAiCompatibleConfig {
        base_url: url,
        api_key: "fixture-key".into(),
        model: "glm-5.3-flash".into(),
        context_window: Some(32768),
        ..Default::default()
    })
    .unwrap()
    .with_output_reserve(8192);
    let conversation = store.create_conversation(None, None).unwrap();
    let mut context = vec![
        ContextMessage::new("system", "必须遵守已经确认的授权与事实约束。".repeat(220)),
        ContextMessage::new("user", "很长的旧对话。".repeat(2200)),
        ContextMessage::new("assistant", "旧轮次已经完成。"),
        ContextMessage::new(
            "user",
            "你看看现在的知识库，找找关于小红书运营、涨粉的知识页，总结一下",
        ),
    ];
    let original = context.clone();
    assert_eq!(
        provider.input_headroom(&context, None).unwrap().unwrap().0,
        0,
        "fixture must reproduce the stale, unfitted history reporting no room"
    );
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
    assert!(
        result.content.contains("四篇已生成摘要"),
        "answer={} context={:?}",
        result.content,
        context
            .iter()
            .rev()
            .take(3)
            .map(|message| &message.content)
            .collect::<Vec<_>>()
    );
    assert!(context.len() < original.len() + 10);
    assert!(
        !context
            .iter()
            .any(|message| message.content.contains("很长的旧对话"))
    );
    crate::ai::budget::validate_context_exchanges(&context).unwrap();
    let requests = server.join().unwrap();
    let chunks = requests
        .iter()
        .flat_map(|request| request["messages"].as_array().unwrap())
        .filter_map(|message| message["content"].as_str())
        .filter(|text| text.contains("<page_summary_input>"))
        .collect::<Vec<_>>()
        .join("\n");
    for tail in tails {
        assert!(chunks.contains(&tail), "missing original tail: {tail}");
    }
    for slug in slugs {
        assert!(chunks.contains(&slug));
    }
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn manual_page_summary_reads_the_whole_imported_article_before_answering() {
    for saved_scope in [true, false] {
        let (store, path) = temporary_database();
        let original = format!(
            "{}。{}。尾部限制：仅在周末使用。",
            "首部事实".repeat(875),
            "中部事实".repeat(875)
        );
        let page =
            crate::wiki::save_text_page(&original, Some("七千字导入文章"), &[], &store).unwrap();
        assert_eq!(page.area, "imported");
        let conversation = store
            .create_wiki_chat_conversation(&page.slug, "summary")
            .unwrap();
        let task = crate::storage::chat_page_tasks::PageTask {
            kind: "local_question".into(),
            pages: vec![store.page_task_basis(&page.slug).unwrap().1],
            start_char: None,
            end_char: None,
        };
        if saved_scope {
            store
                .save_page_task_input(
                    &conversation,
                    "请总结这篇文章，不要只读前2800个字",
                    "manual-summary",
                    &task,
                )
                .unwrap();
        } else {
            store
                .send_message(
                    &conversation,
                    "user",
                    "请总结这篇文章，不要只读前2800个字",
                    None,
                )
                .unwrap();
        }
        let summaries = [
            "首部事实归纳。",
            "中部事实归纳。",
            "尾部限制：仅在周末使用。",
        ];
        let answer = "整页要点如下：首部与中部的事实需要结合阅读；文末明确限制仅在周末使用。";
        let mut responses: Vec<_> = summaries
            .iter()
            .map(|summary| {
                (
                    200,
                    json!({"choices":[{"message":{"content":summary},"finish_reason":"stop"}]}),
                )
            })
            .collect();
        responses.push((
            200,
            json!({"choices":[{"message":{"content":answer},"finish_reason":"stop"}]}),
        ));
        let (url, server) = protocol_http_fixture(responses);
        store
            .upsert_ai_provider_config(&url, "fixture", "fixture-key")
            .unwrap();
        let reply = generate_conversation_reply(&conversation, &store, None).unwrap();
        assert_eq!(reply, answer);
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 4);
        let reconstructed: String = requests[..3]
            .iter()
            .map(|request| {
                assert!(request.get("tools").is_none());
                let messages = request["messages"].as_array().unwrap();
                let chunk = messages.last().unwrap()["content"].as_str().unwrap();
                assert!(chunk.chars().count() <= 3000);
                chunk
            })
            .collect();
        assert_eq!(reconstructed, original);
        let material = requests[3]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|message| {
                message["content"]
                    .as_str()
                    .filter(|text| text.contains("页面任务=full_summary"))
            })
            .unwrap();
        assert!(material.contains(&format!("覆盖本页全部 {} 字", original.chars().count())));
        for summary in summaries {
            assert!(material.contains(summary));
        }
        assert!(material.contains("非逐字原文"));
        assert!(!material.contains("局部问答自动选材"));
        assert_eq!(
            store.get_wiki_page(&page.slug).unwrap().unwrap().content_md,
            original
        );
        assert!(
            store
                .pending_actions_for_conversation(&conversation)
                .unwrap()
                .is_empty()
        );
        if saved_scope {
            assert_eq!(
                store.current_page_task(&conversation).unwrap().unwrap(),
                task
            );
        }
        drop(store);
        let _ = std::fs::remove_file(path);
    }
}
