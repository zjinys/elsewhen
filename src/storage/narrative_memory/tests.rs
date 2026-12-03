use super::*;
use crate::ai::{
    memory::ContextMessage,
    provider::{AiProvider, AiReply},
};

struct Fixture {
    store: Store,
    conversation: String,
    directory: std::path::PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let directory =
            std::env::temp_dir().join(format!("narrative-memory-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let store = Store::open(&directory.join("test.db")).unwrap();
        let conversation = store.create_conversation(Some("memory"), None).unwrap();
        Self {
            store,
            conversation,
            directory,
        }
    }
    fn input(&self, text: &str) -> Source {
        let id = self
            .store
            .send_message(&self.conversation, "user", text, None)
            .unwrap();
        Source {
            id,
            version: hash(text),
            quote: text.into(),
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

#[test]
fn human_edit_is_revision_bound_and_survives_reopen() {
    let fixture = Fixture::new();
    let document = fixture
        .store
        .edit_narrative("empty", "你偏好直接给结论。\n\n你正在开发个人事件系统。")
        .unwrap();
    assert!(document.paragraphs.iter().all(|paragraph| paragraph.manual));
    assert!(fixture.store.edit_narrative("empty", "覆盖旧版本").is_err());
    let reopened = Store::open(&fixture.directory.join("test.db")).unwrap();
    assert_eq!(reopened.narrative_visible().unwrap(), document);
}

#[test]
fn forgetting_blocks_source_and_late_write_without_deleting_original() {
    let fixture = Fixture::new();
    let source = fixture.input("我喜欢先看结论再看解释");
    let document = fixture
        .store
        .save_narrative(
            "empty",
            Document {
                paragraphs: vec![Paragraph {
                    id: "paragraph".into(),
                    text: "你喜欢先看结论。".into(),
                    manual: false,
                    lifetime: Some(Lifetime::Stable),
                    sources: vec![source.clone()],
                }],
                ..Default::default()
            },
        )
        .unwrap();
    let forgotten = fixture
        .store
        .forget_narrative(&document.revision, "paragraph")
        .unwrap();
    assert!(forgotten.paragraphs.is_empty());
    assert!(fixture.store.memory_message_suppressed(&source.id).unwrap());
    assert!(
        fixture
            .store
            .save_narrative(&document.revision, document.clone())
            .is_err()
    );
    assert_eq!(
        fixture.store.list_messages(&fixture.conversation).unwrap()[0].content,
        source.quote
    );
}

#[test]
fn source_change_omits_only_affected_paragraphs() {
    let fixture = Fixture::new();
    let source = fixture.input("我喜欢先看结论再看解释");
    let document = fixture
        .store
        .save_narrative(
            "empty",
            Document {
                paragraphs: vec![
                    Paragraph {
                        id: "automatic".into(),
                        text: "你喜欢先看结论。".into(),
                        manual: false,
                        lifetime: Some(Lifetime::Stable),
                        sources: vec![source.clone()],
                    },
                    Paragraph {
                        id: "manual".into(),
                        text: "人工填写内容".into(),
                        manual: true,
                        lifetime: Some(Lifetime::Stable),
                        sources: vec![],
                    },
                ],
                ..Default::default()
            },
        )
        .unwrap();
    fixture
        .store
        .connection
        .execute(
            "UPDATE conversations SET archived=1 WHERE id=?1",
            [&fixture.conversation],
        )
        .unwrap();
    let visible = fixture.store.narrative_visible().unwrap();
    assert_eq!(visible.revision, document.revision);
    assert_eq!(visible.paragraphs.len(), 1);
    assert_eq!(visible.paragraphs[0].id, "manual");
}

#[test]
fn invalid_document_and_duplicate_identity_cannot_publish() {
    let fixture = Fixture::new();
    let paragraph = Paragraph {
        id: "same".into(),
        text: "人工填写内容".into(),
        manual: true,
        lifetime: Some(Lifetime::Stable),
        sources: vec![],
    };
    assert!(
        fixture
            .store
            .save_narrative(
                "empty",
                Document {
                    paragraphs: vec![paragraph.clone(), paragraph],
                    ..Default::default()
                }
            )
            .is_err()
    );
    assert_eq!(
        fixture.store.narrative_document().unwrap().revision,
        "empty"
    );
}

struct Provider;
#[test]
fn restoring_requires_current_revision_and_preserves_evidence() {
    let fixture = Fixture::new();
    fixture.input("我住上海");
    crate::knowledge_background::narrative::run(&fixture.store, &Provider).unwrap();
    let initial = fixture.store.narrative_visible().unwrap();
    let paragraph = initial.paragraphs[0].clone();
    let forgotten = fixture
        .store
        .forget_narrative(&initial.revision, &paragraph.id)
        .unwrap();
    assert!(
        fixture
            .store
            .narrative_source_suppressed("message", &paragraph.sources[0].id)
            .unwrap()
    );
    assert!(
        fixture
            .store
            .restore_narrative(&initial.revision, &paragraph.id)
            .is_err()
    );
    let restored = fixture
        .store
        .restore_narrative(&forgotten.revision, &paragraph.id)
        .unwrap();
    assert!(restored.forgotten.is_empty());
    assert_eq!(restored.paragraphs, vec![paragraph.clone()]);
    assert!(
        !fixture
            .store
            .narrative_source_suppressed("message", &paragraph.sources[0].id)
            .unwrap()
    );
    assert_eq!(fixture.store.narrative_visible().unwrap(), restored);
}

impl AiProvider for Provider {
    fn generate_reply_with_tools(
        &self,
        messages: Vec<ContextMessage>,
        _tools: Option<&[crate::ai::tool::ToolSpec]>,
    ) -> Result<AiReply> {
        let value: serde_json::Value = serde_json::from_str(&messages.last().unwrap().content)?;
        let mut paragraphs: Vec<serde_json::Value> = value["current"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|paragraph| paragraph["manual"] != true)
            .map(|paragraph| serde_json::json!({"text":paragraph["text"],"sources":paragraph["sources"],"lifetime":paragraph["lifetime"]}))
            .collect();
        paragraphs.push(serde_json::json!({"text":format!("用户自述：{}",value["input"]["quote"].as_str().unwrap()),"sources":[value["input"]],"lifetime":{"kind":"stable"}}));
        Ok(AiReply::text(
            serde_json::json!({"paragraphs":paragraphs}).to_string(),
        ))
    }
}

#[test]
fn worker_publishes_without_approval_and_context_uses_same_revision() {
    let fixture = Fixture::new();
    fixture.input("我喜欢简洁直接的回答");
    assert_eq!(
        crate::knowledge_background::narrative::run(&fixture.store, &Provider).unwrap(),
        1
    );
    let document = fixture.store.narrative_visible().unwrap();
    assert_eq!(document.paragraphs.len(), 1);
    let context = fixture
        .store
        .narrative_context(&fixture.conversation)
        .unwrap()
        .unwrap();
    assert!(context.content.contains(&document.revision));
    assert!(context.content.contains(&document.text()));
    assert_eq!(
        crate::knowledge_background::narrative::run(&fixture.store, &Provider).unwrap(),
        0
    );
    let pending: i64 = fixture
        .store
        .connection
        .query_row(
            "SELECT count(*) FROM pending_actions WHERE action='review_memory'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(pending, 0);
}

#[test]
fn background_update_preserves_human_text() {
    let fixture = Fixture::new();
    fixture
        .store
        .edit_narrative("empty", "我手动写下的偏好。")
        .unwrap();
    fixture.input("我正在开发个人事件系统");
    crate::knowledge_background::narrative::run(&fixture.store, &Provider).unwrap();
    let document = fixture.store.narrative_visible().unwrap();
    assert!(
        document
            .paragraphs
            .iter()
            .any(|paragraph| paragraph.manual && paragraph.text == "我手动写下的偏好。")
    );
    assert_eq!(document.paragraphs.len(), 2);
}

#[test]
fn same_statement_in_two_conversations_retains_both_sources() {
    let fixture = Fixture::new();
    let first = fixture.input("我喜欢简洁直接的回答");
    crate::knowledge_background::narrative::run(&fixture.store, &Provider).unwrap();
    let second_conversation = fixture
        .store
        .create_conversation(Some("second"), None)
        .unwrap();
    let second = fixture
        .store
        .send_message(&second_conversation, "user", "我喜欢简洁直接的回答", None)
        .unwrap();
    crate::knowledge_background::narrative::run(&fixture.store, &Provider).unwrap();
    let document = fixture.store.narrative_document().unwrap();
    let ids: Vec<_> = document
        .paragraphs
        .iter()
        .flat_map(|paragraph| paragraph.sources.iter().map(|source| source.id.as_str()))
        .collect();
    assert!(ids.contains(&first.id.as_str()));
    assert!(ids.contains(&second.as_str()));
}

struct InvalidProvider;

struct LongInputProvider;
struct UnseenSourceProvider(Source);
impl AiProvider for UnseenSourceProvider {
    fn generate_reply_with_tools(
        &self,
        _messages: Vec<ContextMessage>,
        _tools: Option<&[crate::ai::tool::ToolSpec]>,
    ) -> Result<AiReply> {
        Ok(AiReply::text(
            serde_json::json!({"paragraphs":[{"text":"未提供材料中的事实","sources":[self.0],"lifetime":{"kind":"stable"}}]})
                .to_string(),
        ))
    }
}

#[test]
fn a_real_but_unread_source_cannot_be_used_as_evidence() {
    let fixture = Fixture::new();
    fixture.input("我偏好简洁回答。");
    let unseen = fixture.input("我正在研究另一项工作。");
    let original = fixture
        .store
        .edit_narrative("empty", "人工保留的正文。")
        .unwrap();
    let error =
        crate::knowledge_background::narrative::run(&fixture.store, &UnseenSourceProvider(unseen))
            .unwrap_err();
    assert!(error.to_string().contains("memory_unread_source"));
    assert_eq!(fixture.store.narrative_document().unwrap(), original);
}

impl AiProvider for LongInputProvider {
    fn generate_reply_with_tools(
        &self,
        messages: Vec<ContextMessage>,
        _tools: Option<&[crate::ai::tool::ToolSpec]>,
    ) -> Result<AiReply> {
        let value: serde_json::Value = serde_json::from_str(&messages.last().unwrap().content)?;
        let mut source = value["input"].clone();
        assert!(source["quote"].as_str().unwrap().chars().count() > 2000);
        assert!(
            source["quote"]
                .as_str()
                .unwrap()
                .ends_with("我喜欢先看结论。")
        );
        source["quote"] = serde_json::json!("我喜欢先看结论。");
        Ok(AiReply::text(
            serde_json::json!({"paragraphs":[{"text":"你喜欢先看结论。","sources":[source],"lifetime":{"kind":"stable"}}]})
                .to_string(),
        ))
    }
}

#[test]
fn long_inputs_reach_the_model_and_evidence_can_quote_the_end() {
    let fixture = Fixture::new();
    let input = fixture.input(&format!(
        "{}我喜欢先看结论。",
        "这是一段临时任务材料。".repeat(250)
    ));
    crate::knowledge_background::narrative::run(&fixture.store, &LongInputProvider).unwrap();
    let document = fixture.store.narrative_visible().unwrap();
    assert_eq!(document.text(), "你喜欢先看结论。");
    assert_eq!(document.paragraphs[0].sources[0].id, input.id);
    assert_eq!(document.paragraphs[0].sources[0].version, input.version);
    assert_eq!(document.paragraphs[0].sources[0].quote, "我喜欢先看结论。");
}

#[test]
fn forgetting_manual_memory_suppresses_turns_that_used_it() {
    let fixture = Fixture::new();
    let document = fixture
        .store
        .edit_narrative("empty", "我偏好简洁回答。")
        .unwrap();
    let input = fixture.input("请帮我整理今天的计划");
    let run = fixture
        .store
        .create_chat_run(&fixture.conversation, &input.id, "key", "owner")
        .unwrap();
    fixture.store.append_chat_run_event(&run.id, "owner", "request_budget", &serde_json::json!({"narrative_memory":[{"revision":document.revision,"paragraph_ids":[document.paragraphs[0].id]}]})).unwrap();
    assert!(!fixture.store.memory_message_suppressed(&input.id).unwrap());
    fixture
        .store
        .forget_narrative(&document.revision, &document.paragraphs[0].id)
        .unwrap();
    assert!(fixture.store.memory_message_suppressed(&input.id).unwrap());
}

#[test]
fn profile_fields_are_independent_sources_and_large_profiles_do_not_stall() {
    let fixture = Fixture::new();
    let mut profile = crate::storage::goal_grounding::PlanningProfile {
        skills: "擅长写作与研究。".repeat(150),
        resources: "拥有自己的资料库。".repeat(150),
        ..Default::default()
    };
    fixture.store.save_planning_profile(&profile, None).unwrap();
    for _ in 0..2 {
        crate::knowledge_background::narrative::run(&fixture.store, &Provider).unwrap();
    }
    let before = fixture.store.narrative_visible().unwrap();
    assert_eq!(before.paragraphs.len(), 2);
    let (_, version) = fixture.store.planning_profile().unwrap();
    profile.skills = "擅长软件开发".into();
    fixture
        .store
        .save_planning_profile(&profile, version.as_deref())
        .unwrap();
    let after = fixture.store.narrative_visible().unwrap();
    assert_eq!(after.paragraphs.len(), 1);
    assert_eq!(after.paragraphs[0].sources[0].id, "profile/me/resources");
}

struct EditingProvider<'a> {
    store: &'a Store,
}
impl AiProvider for EditingProvider<'_> {
    fn generate_reply_with_tools(
        &self,
        messages: Vec<ContextMessage>,
        tools: Option<&[crate::ai::tool::ToolSpec]>,
    ) -> Result<AiReply> {
        let current = self.store.narrative_document()?;
        self.store
            .edit_narrative(&current.revision, "模型请求期间用户编辑的内容。")?;
        Provider.generate_reply_with_tools(messages, tools)
    }
}

#[test]
fn user_edit_during_model_request_rejects_the_late_draft() {
    let fixture = Fixture::new();
    fixture.input("我喜欢简洁直接的回答");
    assert!(
        crate::knowledge_background::narrative::run(
            &fixture.store,
            &EditingProvider {
                store: &fixture.store
            }
        )
        .is_err()
    );
    assert_eq!(
        fixture.store.narrative_visible().unwrap().text(),
        "模型请求期间用户编辑的内容。"
    );
    let status: String = fixture
        .store
        .connection
        .query_row(
            "SELECT status FROM knowledge_background_runs WHERE task='narrative-memory'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "failed");
}
impl AiProvider for InvalidProvider {
    fn generate_reply_with_tools(
        &self,
        _messages: Vec<ContextMessage>,
        _tools: Option<&[crate::ai::tool::ToolSpec]>,
    ) -> Result<AiReply> {
        Ok(AiReply::text(
            "{\"paragraphs\":[{\"text\":\"无来源的断言\",\"sources\":[],\"lifetime\":{\"kind\":\"stable\"} }]}",
        ))
    }
}

#[test]
fn failed_draft_never_replaces_current_document_and_retries_are_delayed() {
    let fixture = Fixture::new();
    fixture.input("我正在推进项目发布工作");
    let before = fixture
        .store
        .edit_narrative("empty", "我手动记录的情况。")
        .unwrap();
    assert!(crate::knowledge_background::narrative::run(&fixture.store, &InvalidProvider).is_err());
    assert_eq!(fixture.store.narrative_document().unwrap(), before);
    assert_eq!(
        crate::knowledge_background::narrative::run(&fixture.store, &Provider).unwrap(),
        0
    );
}

#[test]
fn unavailable_source_does_not_block_later_input() {
    let fixture = Fixture::new();
    let old = fixture.input("我喜欢简洁直接的回答");
    let doc = fixture
        .store
        .save_narrative(
            "empty",
            Document {
                paragraphs: vec![Paragraph {
                    id: "old".into(),
                    text: old.quote.clone(),
                    manual: false,
                    lifetime: Some(Lifetime::Stable),
                    sources: vec![old],
                }],
                ..Default::default()
            },
        )
        .unwrap();
    fixture
        .store
        .forget_narrative(&doc.revision, "old")
        .unwrap();
    fixture.input("我正在开发个人事件系统");
    crate::knowledge_background::narrative::run(&fixture.store, &Provider).unwrap();
    crate::knowledge_background::narrative::run(&fixture.store, &Provider).unwrap();
    let doc = fixture.store.narrative_visible().unwrap();
    assert_eq!(doc.paragraphs.len(), 1);
    assert!(doc.text().contains("个人事件系统"));
}

#[test]
fn request_guard_rejects_cached_narrative_after_edit_or_forget() {
    let fixture = Fixture::new();
    let document = fixture
        .store
        .edit_narrative("empty", "我偏好简洁直接的回答。")
        .unwrap();
    let message = fixture
        .store
        .narrative_context(&fixture.conversation)
        .unwrap()
        .unwrap();
    assert!(crate::ai::memory::claims::current(&fixture.store, &[message.clone()]).unwrap());
    fixture
        .store
        .forget_narrative(&document.revision, &document.paragraphs[0].id)
        .unwrap();
    assert!(!crate::ai::memory::claims::current(&fixture.store, &[message]).unwrap());
}

#[test]
fn whole_document_edit_records_removed_sources_and_keeps_unchanged_paragraphs() {
    let fixture = Fixture::new();
    let source = fixture.input("我喜欢简洁直接的回答");
    let doc = fixture
        .store
        .save_narrative(
            "empty",
            Document {
                paragraphs: vec![Paragraph {
                    id: "automatic".into(),
                    text: source.quote.clone(),
                    manual: false,
                    lifetime: Some(Lifetime::Stable),
                    sources: vec![source.clone()],
                }],
                ..Default::default()
            },
        )
        .unwrap();
    let unchanged = fixture
        .store
        .edit_narrative(&doc.revision, &source.quote)
        .unwrap();
    assert!(!unchanged.paragraphs[0].manual);
    let changed = fixture
        .store
        .edit_narrative(&unchanged.revision, "我偏好完整解释。")
        .unwrap();
    assert!(changed.paragraphs[0].manual);
    assert!(fixture.store.memory_message_suppressed(&source.id).unwrap());
    assert_eq!(changed.forgotten[0].id, "automatic");
}

#[test]
fn expired_worker_lease_is_recovered_and_live_lease_is_not_replayed() {
    let fixture = Fixture::new();
    let input = fixture.input("我喜欢简洁直接的回答");
    fixture.store.connection.execute("INSERT INTO knowledge_background_runs(id,task,input_key,status,started_at) VALUES('expired','narrative-memory',?1,'running','2020-01-01T00:00:00Z')",[input.id]).unwrap();
    assert_eq!(
        crate::knowledge_background::narrative::run(&fixture.store, &Provider).unwrap(),
        1
    );
    let status: String = fixture
        .store
        .connection
        .query_row(
            "SELECT status FROM knowledge_background_runs WHERE id='expired'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "failed");
    fixture.input("我正在开发个人事件系统");
    fixture.store.connection.execute("INSERT INTO knowledge_background_runs(id,task,input_key,status,started_at) VALUES('live','narrative-memory','next','running',?1)",[chrono::Utc::now().to_rfc3339()]).unwrap();
    assert_eq!(
        crate::knowledge_background::narrative::run(&fixture.store, &Provider).unwrap(),
        0
    );
}

#[test]
fn automatic_expiry_preserves_history_manual_facts_and_blocks_cached_injection() {
    let f = Fixture::new();
    let source = f.input("本周在准备发布，平时偏好简洁回答");
    let at = chrono::Utc::now();
    let document = Document {
        paragraphs: vec![
            Paragraph {
                id: "temporary".into(),
                text: "本周准备发布".into(),
                manual: false,
                lifetime: Some(Lifetime::Temporary {
                    expires_at: (at + chrono::Duration::hours(1)).to_rfc3339(),
                }),
                sources: vec![source.clone()],
            },
            Paragraph {
                id: "stable".into(),
                text: "偏好简洁回答".into(),
                manual: false,
                lifetime: Some(Lifetime::Stable),
                sources: vec![source.clone()],
            },
            Paragraph {
                id: "manual".into(),
                text: "人工长期约束".into(),
                manual: true,
                lifetime: Some(Lifetime::Stable),
                sources: vec![],
            },
        ],
        ..Default::default()
    };
    let saved = f.store.save_narrative("empty", document).unwrap();
    let context = f.store.narrative_context(&f.conversation).unwrap().unwrap();
    let payload: serde_json::Value =
        serde_json::from_str(context.content.split_once('\n').unwrap().1).unwrap();
    assert!(f.store.narrative_context_current_at(&payload, at).unwrap());
    assert!(
        !f.store
            .narrative_context_current_at(&payload, at + chrono::Duration::hours(1))
            .unwrap(),
        "expiry invalidates a cached payload without a document edit"
    );
    assert_eq!(
        f.store.narrative_document().unwrap().revision,
        saved.revision
    );
    assert_eq!(
        f.store.narrative_visible_at(at).unwrap().paragraphs.len(),
        3
    );
    let expired = f
        .store
        .narrative_visible_at(at + chrono::Duration::days(365))
        .unwrap();
    assert_eq!(
        expired
            .paragraphs
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        vec!["stable", "manual"]
    );
    assert!(expired.forgotten.is_empty());
    assert!(
        !f.store
            .narrative_source_suppressed("message", &source.id)
            .unwrap()
    );
    assert_eq!(
        f.store.list_messages(&f.conversation).unwrap()[0].content,
        source.quote
    );
    let mut document = saved.clone();
    document.paragraphs[0].lifetime = Some(Lifetime::Temporary {
        expires_at: (at - chrono::Duration::seconds(1)).to_rfc3339(),
    });
    f.store.save_narrative(&saved.revision, document).unwrap();
    let reopened = Store::open(&f.directory.join("test.db")).unwrap();
    assert!(
        !reopened
            .narrative_context(&f.conversation)
            .unwrap()
            .unwrap()
            .content
            .contains("本周准备发布")
    );
    let visible = reopened.narrative_visible().unwrap();
    reopened
        .edit_narrative(&visible.revision, &visible.text())
        .unwrap();
    assert!(
        !reopened
            .narrative_source_suppressed("message", &source.id)
            .unwrap(),
        "editing visible text must not turn automatic expiry into explicit forgetting"
    );
}

#[test]
fn worker_bounds_temporary_deadline_to_source_time_and_never_renews_old_evidence() {
    struct TemporaryProvider;
    impl AiProvider for TemporaryProvider {
        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            _: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> Result<AiReply> {
            let input: serde_json::Value = serde_json::from_str(&messages.last().unwrap().content)?;
            Ok(AiReply::text(serde_json::json!({"paragraphs":[{"text":"临时准备发布","sources":[input["input"]],"lifetime":{"kind":"temporary","expires_at":"2099-01-01T00:00:00Z"}}]}).to_string()))
        }
    }
    let f = Fixture::new();
    let source = f.input("本周我准备发布");
    f.store
        .connection
        .execute(
            "UPDATE messages SET created_at='2020-01-01T00:00:00Z' WHERE id=?1",
            [&source.id],
        )
        .unwrap();
    crate::knowledge_background::narrative::run(&f.store, &TemporaryProvider).unwrap();
    let first = f.store.narrative_document().unwrap();
    assert!(
        matches!(&first.paragraphs[0].lifetime,Some(Lifetime::Temporary { expires_at }) if expires_at.starts_with("2020-03-31"))
    );
    assert!(f.store.narrative_visible().unwrap().paragraphs.is_empty());
    f.store
        .connection
        .execute(
            "DELETE FROM knowledge_background_runs WHERE task='narrative-memory'",
            [],
        )
        .unwrap();
    crate::knowledge_background::narrative::run(&f.store, &TemporaryProvider).unwrap();
    assert_eq!(
        f.store.narrative_document().unwrap().paragraphs,
        first.paragraphs
    );
    assert!(!f.store.memory_message_suppressed(&source.id).unwrap());
}

#[test]
fn idle_worker_classifies_unclassified_memory_and_expiry_survives_sync() {
    struct Classifier;
    impl AiProvider for Classifier {
        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            _: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> Result<AiReply> {
            let request: serde_json::Value =
                serde_json::from_str(&messages.last().unwrap().content)?;
            assert!(request["source_dates"].is_object());
            let current = &request["current"][0];
            Ok(AiReply::text(serde_json::json!({"paragraphs":[{"text":current["text"],"sources":current["sources"],"lifetime":{"kind":"temporary","expires_at":"2020-01-02T00:00:00Z"}}]}).to_string()))
        }
    }
    let f = Fixture::new();
    let source = f.input("我这周在筹备活动");
    f.store
        .save_narrative(
            "empty",
            Document {
                paragraphs: vec![Paragraph {
                    id: "pending-classification".into(),
                    text: "本周筹备活动".into(),
                    manual: false,
                    lifetime: None,
                    sources: vec![source.clone()],
                }],
                ..Default::default()
            },
        )
        .unwrap();
    // Source extraction is already finished; no new input arrives.
    f.store.connection.execute("INSERT INTO knowledge_background_runs(id,task,input_key,status,started_at) VALUES('done','narrative-memory',?1,'succeeded',datetime('now'))",[&source.id]).unwrap();
    assert_eq!(
        crate::knowledge_background::narrative::run(&f.store, &Classifier).unwrap(),
        1
    );
    assert!(f.store.narrative_visible().unwrap().paragraphs.is_empty());
    assert_eq!(
        crate::knowledge_background::narrative::run(&f.store, &Classifier).unwrap(),
        0
    );
    let encoded = serde_json::to_string(&f.store.narrative_document().unwrap()).unwrap();
    let other = Fixture::new();
    other
        .store
        .write_sync_memory("document:personal", &encoded)
        .unwrap();
    assert_eq!(
        other.store.narrative_document().unwrap(),
        f.store.narrative_document().unwrap()
    );
    let p = &other.store.narrative_document().unwrap().paragraphs[0];
    assert!(!p.active_at(chrono::Utc::now()).unwrap());
    assert!(
        other
            .store
            .narrative_document()
            .unwrap()
            .forgotten
            .is_empty()
    );
}

#[test]
fn lifetime_validation_protects_manual_content_and_malformed_deadlines() {
    let f = Fixture::new();
    for (manual, expires_at) in [(true, "2020-01-01T00:00:00Z"), (false, "tomorrow")] {
        let source = f.input("我准备发布");
        let invalid = Document {
            paragraphs: vec![Paragraph {
                id: "invalid".into(),
                text: "准备发布".into(),
                manual,
                lifetime: Some(Lifetime::Temporary {
                    expires_at: expires_at.into(),
                }),
                sources: vec![source],
            }],
            ..Default::default()
        };
        assert!(f.store.save_narrative("empty", invalid.clone()).is_err());
        assert!(
            crate::storage::sync::reading_artifacts::validate_memory(
                "document:personal",
                &serde_json::to_string(&invalid).unwrap()
            )
            .is_err()
        );
    }
}

#[test]
fn old_evidence_cannot_promote_temporary_memory_but_stable_fact_stays_stable() {
    struct FixedReply(serde_json::Value);
    impl AiProvider for FixedReply {
        fn generate_reply_with_tools(
            &self,
            _: Vec<ContextMessage>,
            _: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> Result<AiReply> {
            Ok(AiReply::text(self.0.to_string()))
        }
    }
    let f = Fixture::new();
    let source = f.input("我偏好简洁，最近准备发布");
    f.store
        .save_narrative(
            "empty",
            Document {
                paragraphs: vec![
                    Paragraph {
                        id: "stable".into(),
                        text: "偏好简洁".into(),
                        manual: false,
                        lifetime: Some(Lifetime::Stable),
                        sources: vec![source.clone()],
                    },
                    Paragraph {
                        id: "temporary".into(),
                        text: "准备发布".into(),
                        manual: false,
                        lifetime: Some(Lifetime::Temporary {
                            expires_at: "2020-01-02T00:00:00Z".into(),
                        }),
                        sources: vec![source.clone()],
                    },
                ],
                ..Default::default()
            },
        )
        .unwrap();
    let reply = FixedReply(serde_json::json!({"paragraphs":[
        {"text":"偏好简洁","sources":[source],"lifetime":{"kind":"stable"}},
        {"text":"即将发布","sources":[{"id":source.id,"version":source.version,"quote":"准备发布"}],"lifetime":{"kind":"stable"}}
    ]}));
    crate::knowledge_background::narrative::run(&f.store, &reply).unwrap();
    assert_eq!(f.store.narrative_visible().unwrap().text(), "偏好简洁");
    let current = f.input("最近仍在准备发布");
    let reply = FixedReply(serde_json::json!({"paragraphs":[
        {"text":"偏好简洁","sources":[source],"lifetime":{"kind":"stable"}},
        {"text":"即将发布","sources":[current],"lifetime":{"kind":"temporary","expires_at":(chrono::Utc::now()+chrono::Duration::days(7)).to_rfc3339()}}
    ]}));
    crate::knowledge_background::narrative::run(&f.store, &reply).unwrap();
    assert_eq!(f.store.narrative_visible().unwrap().paragraphs.len(), 2);
}

#[test]
fn explicit_restoration_of_expired_forgotten_memory_is_human_protected() {
    let f = Fixture::new();
    let source = f.input("曾经在准备发布");
    let doc = f
        .store
        .save_narrative(
            "empty",
            Document {
                paragraphs: vec![Paragraph {
                    id: "temporary".into(),
                    text: "准备发布".into(),
                    manual: false,
                    lifetime: Some(Lifetime::Temporary {
                        expires_at: "2020-01-01T00:00:00Z".into(),
                    }),
                    sources: vec![source.clone()],
                }],
                ..Default::default()
            },
        )
        .unwrap();
    let forgotten = f
        .store
        .forget_narrative(&doc.revision, "temporary")
        .unwrap();
    assert!(f.store.memory_message_suppressed(&source.id).unwrap());
    let restored = f
        .store
        .restore_narrative(&forgotten.revision, "temporary")
        .unwrap();
    assert!(restored.paragraphs[0].manual);
    assert_eq!(restored.paragraphs[0].lifetime, Some(Lifetime::Stable));
    assert_eq!(f.store.narrative_visible().unwrap().text(), "准备发布");
}
