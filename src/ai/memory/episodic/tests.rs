use super::*;
use crate::ai::memory::{ContextMessage, history};

pub(super) struct Fixture {
    pub(super) store: Store,
    root: std::path::PathBuf,
    pub(super) target: String,
    pub(super) source: String,
}
impl Fixture {
    pub(super) fn new() -> Self {
        let root = std::env::temp_dir().join(format!("episodic-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let store = Store::open(&root.join("test.db")).unwrap();
        let target = store.create_conversation(Some("现在"), None).unwrap();
        let source = store
            .create_conversation(Some("较早的方案讨论"), None)
            .unwrap();
        Self {
            store,
            root,
            target,
            source,
        }
    }
    pub(super) fn send(&self, role: &str, text: &str, parent: Option<&str>) -> String {
        self.store
            .send_message(&self.source, role, text, parent)
            .unwrap()
    }
    pub(super) fn index(&self) {
        while !self.store.refresh_conversation_search_batch().unwrap() {}
    }
    fn search(&self, q: &str) -> Value {
        search(&self.store, &self.target, &json!({"query":q})).unwrap()
    }
    fn read(&self, id: &str, extra: Value) -> Value {
        let m = message(&self.store, id, &self.source).unwrap().unwrap();
        let mut args = json!({"conversation_id":self.source,"anchor_message_id":id,"expected_source_version":version(&m)});
        for (key, value) in extra.as_object().unwrap() {
            args[key] = value.clone();
        }
        read(&self.store, &self.target, &args).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn episodic_search_reports_lag_rebuilds_and_finds_chinese_and_alternates() {
    let f = Fixture::new();
    let id = f.send("user", "小红书运营方案，先做受众定位。", None);
    let lag = f.search("小红书");
    assert_eq!(lag["coverage"]["complete"], false);
    assert_eq!(lag["matches"], json!([]));
    f.index();
    let hit = f.search("小红书");
    assert_eq!(hit["coverage"]["complete"], true);
    assert_eq!(hit["matches"][0]["message"]["message_id"], id);
    let hit = search(
        &f.store,
        &f.target,
        &json!({"query":"Xiaohongshu","alternate_queries":["小红书"]}),
    )
    .unwrap();
    assert_eq!(hit["matches"].as_array().unwrap().len(), 1);
    f.store.rebuild_conversation_search().unwrap();
    assert_eq!(f.search("小红书")["coverage"]["complete"], false);
    f.index();
    assert_eq!(f.search("小红书")["matches"].as_array().unwrap().len(), 1);
}

#[test]
fn episodic_turns_use_actual_links_for_late_multiple_and_missing_replies() {
    let f = Fixture::new();
    let first = f.send("user", "第一个问题：受众定位", None);
    let second = f.send("user", "第二个问题：发布时间", Some(&first));
    let late = f.send("assistant", "这是给第一个问题的回复", Some(&second));
    // Deliberately bind a late answer to the first input, not its causal parent.
    f.store
        .connection
        .execute(
            "DELETE FROM message_response_links WHERE message_id=?1",
            [&late],
        )
        .unwrap();
    f.store
        .connection
        .execute(
            "INSERT INTO message_response_links VALUES(?1,?2)",
            params![late, first],
        )
        .unwrap();
    let regenerated = f.send("assistant", "另一个分支的受众建议", Some(&first));
    f.store
        .connection
        .execute(
            "INSERT OR IGNORE INTO message_response_links VALUES(?1,?2)",
            params![regenerated, first],
        )
        .unwrap();
    let unpaired = f.send("assistant", "无法确定对应输入的建议", None);
    let value = f.read(&first, json!({"before":0,"after":3}));
    let text = value.to_string();
    assert!(text.contains("第一个问题的回复"));
    assert!(text.contains("另一个分支"));
    assert!(!text.contains("第二个问题："));
    assert_eq!(value["responses_available"], 2);
    assert_eq!(
        f.read(&unpaired, json!({"before":0,"after":0}))["relation_gaps"],
        true
    );
    let second_value = f.read(&second, json!({"before":0,"after":3}));
    assert!(!second_value.to_string().contains("这是给第一个问题的回复"));
}

#[test]
fn episodic_versions_exclusions_withdrawal_and_retry_remove_old_results() {
    let f = Fixture::new();
    let id = f.send("user", "部署方案选择单区域，预算有限", None);
    f.index();
    let hit = f.search("部署方案");
    assert!(current(&f.store, &f.target, &hit).unwrap());
    let args = json!({"conversation_id":f.source,"anchor_message_id":id,"expected_source_version":hit["matches"][0]["expected_source_version"]});
    f.store
        .connection
        .execute(
            "UPDATE messages SET content='已改变的预算' WHERE id=?1",
            [&id],
        )
        .unwrap();
    assert!(
        read(&f.store, &f.target, &args)
            .unwrap_err()
            .to_string()
            .contains("source_changed")
    );
    let mut context = vec![ContextMessage::new("tool", hit.to_string())];
    assert!(!history::context_current(&f.store, &f.target, &context).unwrap());
    history::refresh(&f.store, &f.target, &mut context);
    assert!(!context[0].content.contains("预算有限"));
    f.index();
    assert!(
        f.search("部署方案")["matches"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    f.store
        .connection
        .execute(
            "UPDATE messages SET content='新的部署方案' WHERE id=?1",
            [&id],
        )
        .unwrap();
    f.index();
    let hit = f.search("部署方案");
    assert!(!hit["matches"].as_array().unwrap().is_empty());
    f.store
        .connection
        .execute(
            "INSERT INTO conversation_history_exclusions(source_id,target_id) VALUES(?1,?2)",
            params![f.source, f.target],
        )
        .unwrap();
    assert!(
        f.search("部署方案")["matches"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(!current(&f.store, &f.target, &hit).unwrap());
    f.store
        .connection
        .execute("DELETE FROM conversation_history_exclusions", [])
        .unwrap();
    let event = f
        .store
        .insert_event(crate::event::NewEvent::now("新的部署方案"))
        .unwrap();
    f.store.connection.execute("INSERT INTO chat_input_effects(input_message_id,event_id,created_at) VALUES(?1,?2,'t')",params![id,event]).unwrap();
    f.store
        .set_event_recordability(&event, false, "撤回来源")
        .unwrap();
    assert!(
        f.search("部署方案")["matches"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(!current(&f.store, &f.target, &hit).unwrap());
}

#[test]
fn episodic_long_original_continues_with_character_offsets_and_filters() {
    let f = Fixture::new();
    let original = format!("{}中文尾部关键主题{}", "甲".repeat(5000), "乙".repeat(2000));
    let id = f.send("user", &original, None);
    f.index();
    let hits = f.search("关键主题");
    let m = &hits["matches"][0]["message"];
    assert!(m["excerpt"].as_str().unwrap().contains("关键主题"));
    assert!(m["start_char"].as_u64().unwrap() > 4000);
    let mut offset = 0;
    let mut rebuilt = String::new();
    loop {
        let value = f.read(
            &id,
            json!({"before":0,"after":0,"start_char":offset,"max_chars":900}),
        );
        let m = &value["messages"][0];
        rebuilt.push_str(m["excerpt"].as_str().unwrap());
        match m["next_start_char"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    assert_eq!(rebuilt, original);
    assert!(
        search(
            &f.store,
            &f.target,
            &json!({"query":"关键主题","from":"昨天"})
        )
        .is_err()
    );
    let filtered = search(
        &f.store,
        &f.target,
        &json!({"query":"关键主题","conversation_ids":[f.target]}),
    )
    .unwrap();
    assert!(filtered["matches"].as_array().unwrap().is_empty());
}

#[test]
fn episodic_finished_goal_remains_history_but_archived_conversation_does_not() {
    let f = Fixture::new();
    f.send("user", "过去的方案与条件", None);
    f.index();
    let goal = f
        .store
        .create_goal("完成的旧方案", crate::storage::GoalPhase::Near)
        .unwrap();
    f.store
        .connection
        .execute(
            "UPDATE goals SET status='completed' WHERE id=?1",
            [&goal.id],
        )
        .unwrap();
    f.store
        .connection
        .execute(
            "UPDATE conversations SET assistant_mode='goal_mentor',goal_id=?2 WHERE id=?1",
            params![f.source, goal.id],
        )
        .unwrap();
    let hit = f.search("方案");
    assert_eq!(hit["matches"].as_array().unwrap().len(), 1);
    assert_eq!(
        hit["matches"][0]["current_state"]["goal_status"],
        "completed"
    );
    f.store
        .connection
        .execute(
            "UPDATE conversations SET archived=1 WHERE id=?1",
            [&f.source],
        )
        .unwrap();
    assert!(f.search("方案")["matches"].as_array().unwrap().is_empty());
    assert!(!current(&f.store, &f.target, &hit).unwrap());
}

#[test]
fn episodic_directory_retrieves_aliases_and_persists_invalid_responses() {
    use crate::ai::provider::{AiProvider, AiReply};
    struct Model {
        bad: bool,
    }
    impl AiProvider for Model {
        fn generate_reply_with_tools(
            &self,
            _: Vec<ContextMessage>,
            _: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> Result<AiReply> {
            Ok(AiReply::text(if self.bad {
                "invalid output".to_owned()
            } else {
                json!({"topic":"受众定位","aliases":["audience segmentation"],"notes":[{"kind":"user_choice","actor":"user","quote":"先做受众定位"}]}).to_string()
            }))
        }
    }
    let f = Fixture::new();
    let id = f.send("user", "我选择先做受众定位", None);
    f.index();
    assert_eq!(directory::run(&f.store, &Model { bad: false }).unwrap(), 1);
    let found = f.search("audience segmentation");
    assert_eq!(found["directory_matches"].as_array().unwrap().len(), 1);
    assert_eq!(
        found["directory_matches"][0]["generated_topic"]["not_original_evidence"],
        true
    );
    assert!(current(&f.store, &f.target, &found).unwrap());
    f.store
        .connection
        .execute(
            "UPDATE messages SET content='改为其他方案' WHERE id=?1",
            [&id],
        )
        .unwrap();
    assert!(!current(&f.store, &f.target, &found).unwrap());
    assert!(
        f.search("audience")["directory_matches"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    f.index();
    assert!(directory::run(&f.store, &Model { bad: true }).is_err());
    let count: i64 = f
        .store
        .connection
        .query_row(
            "SELECT COUNT(*) FROM conversation_topic_artifacts",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 2);
    let topics: i64 = f
        .store
        .connection
        .query_row("SELECT COUNT(*) FROM conversation_topics", [], |r| r.get(0))
        .unwrap();
    assert_eq!(topics, 0);
}

#[test]
fn episodic_directory_late_results_never_revive_deleted_sources() {
    use crate::ai::provider::{AiProvider, AiReply};
    struct Deleting<'a> {
        store: &'a Store,
        id: String,
    }
    impl AiProvider for Deleting<'_> {
        fn generate_reply_with_tools(
            &self,
            _: Vec<ContextMessage>,
            _: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> Result<AiReply> {
            self.store
                .connection
                .execute("DELETE FROM messages WHERE id=?1", [&self.id])?;
            Ok(AiReply::text(
                json!({"topic":"旧主题","aliases":[],"notes":[]}).to_string(),
            ))
        }
    }
    let f = Fixture::new();
    let id = f.send("user", "旧主题讨论", None);
    f.index();
    assert!(
        directory::run(
            &f.store,
            &Deleting {
                store: &f.store,
                id
            }
        )
        .is_err()
    );
    let count: i64 = f
        .store
        .connection
        .query_row(
            "SELECT COUNT(*) FROM conversation_topic_artifacts",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
    assert!(f.search("旧主题")["matches"].as_array().unwrap().is_empty());
}

#[test]
fn episodic_tools_enforce_serialized_budget_and_keep_continuation() {
    use crate::ai::tool::{ToolCall, ToolRegistry, ToolRuntime, dispatch_with_knowledge};
    let f = Fixture::new();
    let id = f.send("user", &"长文部署条件".repeat(2000), None);
    f.index();
    let m = message(&f.store, &id, &f.source).unwrap().unwrap();
    let result = dispatch_with_knowledge(
        &ToolCall::new(
            "read_conversation_turns",
            json!({"conversation_id":f.source,"anchor_message_id":id,"expected_source_version":version(&m),"before":0,"after":0,"max_chars":6000}),
        ),
        &ToolRegistry::default(),
        &f.store,
        &f.target,
        &[],
        ToolRuntime {
            result_budget: Some((1600, "test")),
            ..Default::default()
        },
    );
    assert!(result.success, "{}", result.content);
    assert!(
        crate::ai::budget::text_tokens("test", &Value::String(result.content.clone()).to_string())
            <= 1600
    );
    let value: Value = serde_json::from_str(&result.content).unwrap();
    assert!(value["messages"][0]["next_start_char"].as_u64().unwrap() > 0);
    assert_eq!(value["messages"][0]["complete"], false);
}

#[test]
fn episodic_agent_calls_search_then_expands_original_evidence() {
    use crate::ai::provider::{AiProvider, AiReply};
    use crate::ai::tool::{ToolCall, ToolRegistry, ToolSpec};
    struct Model {
        calls: std::cell::Cell<usize>,
    }
    impl AiProvider for Model {
        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            tools: Option<&[ToolSpec]>,
        ) -> Result<AiReply> {
            let step = self.calls.get();
            self.calls.set(step + 1);
            if let Some(tools) = tools {
                assert!(tools.iter().any(|s| s.name == "search_conversations"));
            }
            let mut reply = AiReply::text("");
            if step == 0 {
                reply.tool_calls = vec![ToolCall::new(
                    "search_conversations",
                    json!({"query":"部署预算"}),
                )];
            } else if step == 1 {
                let value = messages
                    .iter()
                    .rev()
                    .filter_map(|m| serde_json::from_str::<Value>(&m.content).ok())
                    .find(|v| v["kind"] == "search_conversations")
                    .context("search_receipt_missing")?;
                let hit = &value["matches"][0];
                reply.tool_calls = vec![ToolCall::new(
                    "read_conversation_turns",
                    json!({"conversation_id":hit["conversation_id"],"anchor_message_id":hit["anchor_message_id"],"expected_source_version":hit["expected_source_version"],"before":1,"after":1}),
                )];
            } else {
                assert!(
                    messages
                        .iter()
                        .any(|m| m.content.contains("read_conversation_turns")
                            && m.content.contains("用户暂未认可")),
                    "step={step} messages={:?}",
                    messages
                        .iter()
                        .map(|m| (&m.role, &m.content))
                        .collect::<Vec<_>>()
                );
                reply.content="当时助手建议多区域，但用户只提出部署预算有限，尚无明确采纳；当前预算是否改变还需要核实。".into();
            }
            Ok(reply)
        }
    }
    let f = Fixture::new();
    let id = f.send("user", "部署预算有限，尚未决定", None);
    let reply = f.send("assistant", "建议多区域，用户暂未认可", Some(&id));
    f.store
        .connection
        .execute(
            "INSERT OR IGNORE INTO message_response_links VALUES(?1,?2)",
            params![reply, id],
        )
        .unwrap();
    f.index();
    let q = "之前部署预算那个方案，当时为什么没采用？";
    f.store.send_message(&f.target, "user", q, None).unwrap();
    let mut context = vec![ContextMessage::new("user", q)];
    let provider = Model {
        calls: std::cell::Cell::new(0),
    };
    let outcome = crate::ai::conversation::run_agent_loop(
        &provider,
        "fixture",
        &mut context,
        &ToolRegistry::default(),
        &f.store,
        &f.target,
        chrono::Utc::now(),
    )
    .unwrap();
    assert!(outcome.content.contains("尚无明确采纳"));
    assert_eq!(provider.calls.get(), 3);
}

#[test]
fn episodic_deduplication_preserves_unread_suffix() {
    let f = Fixture::new();
    let id = f.send("user", &"部署方案中文原文".repeat(200), None);
    let first = f.read(&id, json!({"before":0,"after":0,"max_chars":100}));
    let context = vec![ContextMessage::new("tool", first.to_string())];
    let same: Value =
        serde_json::from_str(&deduplicate_visible(&first.to_string(), &context).unwrap()).unwrap();
    assert_eq!(same["messages"], json!([]));
    let next = f.read(
        &id,
        json!({"before":0,"after":0,"start_char":100,"max_chars":100}),
    );
    let remaining: Value =
        serde_json::from_str(&deduplicate_visible(&next.to_string(), &context).unwrap()).unwrap();
    assert_eq!(remaining["messages"].as_array().unwrap().len(), 1);
}

#[test]
fn episodic_goal_state_change_invalidates_prepared_history_and_topics_pause() {
    use crate::ai::provider::{AiProvider, AiReply};
    struct NoCalls;
    impl AiProvider for NoCalls {
        fn generate_reply_with_tools(
            &self,
            _: Vec<ContextMessage>,
            _: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> Result<AiReply> {
            panic!("paused worker must not call model")
        }
    }
    let f = Fixture::new();
    f.send("user", "部署方案", None);
    f.index();
    let goal = f
        .store
        .create_goal("部署", crate::storage::GoalPhase::Near)
        .unwrap();
    f.store
        .connection
        .execute(
            "UPDATE conversations SET goal_id=?2 WHERE id=?1",
            params![f.source, goal.id],
        )
        .unwrap();
    let hit = f.search("部署方案");
    assert!(current(&f.store, &f.target, &hit).unwrap());
    f.store
        .connection
        .execute(
            "UPDATE goals SET status='completed' WHERE id=?1",
            [&goal.id],
        )
        .unwrap();
    assert!(!current(&f.store, &f.target, &hit).unwrap());
    f.store
        .connection
        .execute(
            "UPDATE dataset_content_language SET output_locale='unsupported'",
            [],
        )
        .unwrap();
    assert_eq!(directory::run(&f.store, &NoCalls).unwrap(), 0);
}

#[test]
fn episodic_legacy_shared_payload_is_never_reused() {
    let f = Fixture::new();
    let mut context=vec![ContextMessage::new("tool",json!({"conversation_history":null,"shared_history":[{"conversation_id":f.source,"turns":[{"messages":[{"excerpt":"旧授权快照"}]}]}]}).to_string())];
    assert!(!history::context_current(&f.store, &f.target, &context).unwrap());
    history::refresh(&f.store, &f.target, &mut context);
    assert!(!context[0].content.contains("旧授权快照"));
}

#[test]
fn search_pages_reach_later_evidence_and_reject_changed_sources() {
    let f = Fixture::new();
    let mut expected = std::collections::BTreeSet::new();
    for n in 0..12 {
        expected.insert(f.send("user", &format!("分页证据 distinct{n}"), None));
    }
    f.index();
    let mut args = json!({"query":"分页证据","limit":2});
    let first = search(&f.store, &f.target, &args).unwrap();
    let original_cursor = first["next_cursor"].clone();
    let mut seen = std::collections::BTreeSet::new();
    loop {
        let page = search(&f.store, &f.target, &args).unwrap();
        for hit in page["matches"].as_array().unwrap() {
            assert!(seen.insert(hit["anchor_message_id"].as_str().unwrap().to_string()));
        }
        if page["next_cursor"].is_null() { break; }
        args["cursor"] = page["next_cursor"].clone();
    }
    assert_eq!(seen, expected);
    f.send("user", "分页证据新增", None);
    f.index();
    args["cursor"] = original_cursor;
    assert!(search(&f.store, &f.target, &args).unwrap_err().to_string().contains("stale"));
}
