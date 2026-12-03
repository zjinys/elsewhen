use super::*;
use crate::ai::{provider::ProviderEvent, tool::ToolSpec};
use std::cell::{Cell, RefCell};

// 公共测试辅助（原文件平移，pub(super) 供分组子文件复用）。
pub(super) struct TempDatabase(std::path::PathBuf);
impl Drop for TempDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(format!("{}-wal", self.0.display()));
        let _ = std::fs::remove_file(format!("{}-shm", self.0.display()));
    }
}

pub(super) fn fixture() -> (TempDatabase, Store, String) {
    let path =
        std::env::temp_dir().join(format!("elsewhen-summary-ai-{}.db", uuid::Uuid::new_v4()));
    let store = Store::open(&path).unwrap();
    let conversation = store
        .create_conversation(Some("summary fixture"), None)
        .unwrap();
    (TempDatabase(path), store, conversation)
}

pub(super) fn add_history(store: &Store, conversation: &str) -> String {
    store
        .send_message(
            conversation,
            "user",
            &format!("不要改动原文。{}", "historical background ".repeat(2000)),
            None,
        )
        .unwrap();
    store
        .send_message(
            conversation,
            "assistant",
            "方案仍待审阅，不代表已经执行。",
            None,
        )
        .unwrap();
    store
        .send_message(conversation, "user", "保留最近完整交换", None)
        .unwrap();
    store
        .send_message(conversation, "assistant", "这是最近答复", None)
        .unwrap();
    store
        .send_message(conversation, "user", "当前问题必须原样保留", None)
        .unwrap()
}

pub(super) fn context(store: &Store, conversation: &str) -> Vec<ContextMessage> {
    let mut context = vec![ContextMessage::new("system", "required rules")];
    context.extend(
        store
            .list_messages(conversation)
            .unwrap()
            .into_iter()
            .map(ContextMessage::from_record),
    );
    context
}

pub(super) fn good_reply() -> AiReply {
    AiReply::text(
        json!({
            "goals":["整理任务"],"constraints":["不修改原文"],"facts":[],
            "decisions":[],"unfinished":["方案等待审阅，尚未执行"]
        })
        .to_string(),
    )
}

struct FakeProvider {
    requests: Cell<usize>,
    reply: AiReply,
    on_request: RefCell<Option<Box<dyn FnOnce()>>>,
}

impl FakeProvider {
    fn new(reply: AiReply) -> Self {
        Self {
            requests: Cell::new(0),
            reply,
            on_request: RefCell::new(None),
        }
    }
}

impl AiProvider for FakeProvider {
    fn generate_reply_with_tools(
        &self,
        messages: Vec<ContextMessage>,
        tools: Option<&[ToolSpec]>,
    ) -> Result<AiReply> {
        assert!(tools.is_none());
        assert_eq!(
            messages.len(),
            2,
            "summary data is one required input, not trimmable history"
        );
        assert_eq!(messages[1].role, "user");
        self.requests.set(self.requests.get() + 1);
        if let Some(action) = self.on_request.borrow_mut().take() {
            action();
        }
        Ok(self.reply.clone())
    }
    fn generate_observed(
        &self,
        messages: Vec<ContextMessage>,
        tools: Option<&[ToolSpec]>,
        observer: &mut dyn FnMut(ProviderEvent<'_>) -> Result<()>,
    ) -> Result<AiReply> {
        observer(ProviderEvent::Poll)?;
        observer(ProviderEvent::TextDelta("摘要内部正文，不应进入用户回复"))?;
        let result = self.generate_reply_with_tools(messages, tools)?;
        observer(ProviderEvent::Poll)?;
        Ok(result)
    }
}

#[test]
fn summary_json_accepts_complete_fence_but_rejects_prose_and_empty_answers() {
    let reply = good_reply();
    assert!(
        parse_body(
            &AiReply::text(format!("```json\n{}\n```", reply.content)),
            "test"
        )
        .is_ok()
    );
    assert!(
        parse_body(
            &AiReply::text(format!("Here is the summary: {}", reply.content)),
            "test"
        )
        .is_err()
    );
    let error = parse_body(&AiReply::text(""), "test")
        .unwrap_err()
        .to_string();
    assert!(error.contains("响应为空"));
}

#[test]
fn malformed_summary_retains_actual_usage_and_shared_cooldown() {
    let (_database, store, conversation) = fixture();
    add_history(&store, &conversation);
    let provider = FakeProvider::new(AiReply {
        usage: Some(crate::ai::provider::TokenUsage {
            prompt_tokens: 123,
            completion_tokens: 45,
            total_tokens: 168,
            prompt_cached_tokens: Some(12),
        }),
        ..AiReply::text("invalid summary JSON")
    });
    let messages = store.list_messages(&conversation).unwrap();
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
    assert!(builder.build(&messages[..1]).is_err());
    let record: (String, i64, i64, i64, i64) = store.connection.query_row(
        "SELECT status,physical_requests,prompt_tokens,completion_tokens,cached_tokens FROM chat_compaction_attempts WHERE conversation_id=?1",
        [&conversation],
        |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?)),
    ).unwrap();
    assert_eq!(record, ("failed".into(), 1, 123, 45, 12));
    let error = builder
        .build(&messages[..1])
        .err()
        .expect("failed attempt must cool down");
    assert!(error.to_string().contains("status=failed"), "{error}");
    assert_eq!(provider.requests.get(), 1);
    let first_key: String = store
        .connection
        .query_row(
            "SELECT basis FROM chat_compaction_attempts WHERE conversation_id=?1",
            [&conversation],
            |r| r.get(0),
        )
        .unwrap();
    store
        .connection
        .execute(
            "UPDATE chat_compaction_attempts SET retry_after='2000-01-01' WHERE basis=?1",
            [&first_key],
        )
        .unwrap();
    let healthy = FakeProvider::new(good_reply());
    background_preheat_with(
        &store,
        &conversation,
        &healthy,
        "fixture",
        "fixture",
        "fixture",
        1800,
    )
    .unwrap();
    assert_eq!(
        store
            .connection
            .query_row(
                "SELECT status FROM chat_compaction_attempts WHERE basis=?1",
                [&first_key],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "completed"
    );
    let restored = crate::ai::memory::prepare_uncompressed_context(&conversation, &store).unwrap();
    assert!(
        restored
            .iter()
            .any(|m| m.segment.purpose == SegmentPurpose::Summary)
    );
    assert!(restored.iter().any(|m| m.content == "当前问题必须原样保留"));
    assert!(
        !restored
            .iter()
            .any(|m| m.segment.purpose == SegmentPurpose::BudgetNotice)
    );
}

#[test]
fn failed_background_summary_cools_down_and_provider_change_can_retry() {
    let (_db, store, conversation) = fixture();
    add_history(&store, &conversation);
    let provider = FakeProvider::new(AiReply::text("not JSON"));
    background_preheat_with(
        &store,
        &conversation,
        &provider,
        "test",
        "basis",
        "test",
        2000,
    )
    .unwrap();
    let calls = provider.requests.get();
    assert!(calls > 0);
    background_preheat_with(
        &store,
        &conversation,
        &provider,
        "test",
        "basis",
        "test",
        2000,
    )
    .unwrap();
    assert_eq!(provider.requests.get(), calls);
    background_preheat_with(
        &store,
        &conversation,
        &provider,
        "test",
        "new-basis",
        "test",
        2000,
    )
    .unwrap();
    assert!(provider.requests.get() > calls);
    let calls = provider.requests.get();
    store.connection.execute("UPDATE knowledge_background_runs SET started_at=datetime('now','-16 minutes') WHERE task='summary-preheat'",[]).unwrap();
    store
        .connection
        .execute(
            "UPDATE chat_compaction_attempts SET retry_after='2000-01-01' WHERE status='failed'",
            [],
        )
        .unwrap();
    background_preheat_with(
        &store,
        &conversation,
        &provider,
        "test",
        "new-basis",
        "test",
        2000,
    )
    .unwrap();
    assert!(provider.requests.get() > calls);
}

mod page_marks {
    use super::*;

    #[test]
    fn process_exit_during_checkpoint_and_completion_keeps_durable_state_atomic() {
        if let Ok(path) = std::env::var("ELSEWHEN_CHECKPOINT_CRASH_FIXTURE") {
            let mut store = Store::open(std::path::Path::new(&path)).unwrap();
            let run_id = std::env::var("ELSEWHEN_CHECKPOINT_CRASH_RUN").unwrap();
            let conversation = store.chat_run_conversation(&run_id).unwrap();
            store.chat_run_identity = Some(crate::ai::generation::RunIdentity {
                id: run_id.clone(),
                owner: "crash-worker".into(),
                started_at: Instant::now(),
            });
            let original = store.active_page_mark(&conversation).unwrap().unwrap();
            let _transaction = store.begin_write_transaction().unwrap().unwrap();
            store
                .install_page_checkpoint(
                    &conversation,
                    &original.boundary_message_id,
                    &original.summary_node_id,
                    Some(&original),
                )
                .unwrap();
            store
                .finish_chat_run(
                    &run_id,
                    "crash-worker",
                    "completed",
                    Some("uncommitted final answer"),
                    None,
                )
                .unwrap();
            std::process::exit(31);
        }
        let (_temp, store, conversation) = fixture();
        let input = add_history(&store, &conversation);
        let boundary = first_message_id(&store, &conversation);
        let id = super::generate_page_mark(
            &store,
            &conversation,
            &boundary,
            &FakeProvider::new(boundary_reply()),
            "fixture",
            "crash-basis",
            "fixture",
            "auto",
        )
        .unwrap();
        let original = store.page_mark_by_id(&id).unwrap().unwrap();
        let run = store
            .create_chat_run(&conversation, &input, "crash", "crash-worker")
            .unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact","ai::summary::tests::page_marks::process_exit_during_checkpoint_and_completion_keeps_durable_state_atomic"])
            .env("ELSEWHEN_CHECKPOINT_CRASH_FIXTURE",&store.path)
            .env("ELSEWHEN_CHECKPOINT_CRASH_RUN",&run.id)
            .stdout(std::process::Stdio::null()).status().unwrap();
        assert_eq!(status.code(), Some(31));
        let reopened = Store::open(&store.path).unwrap();
        assert_eq!(
            reopened
                .active_page_mark(&conversation)
                .unwrap()
                .unwrap()
                .revision,
            original.revision
        );
        assert!(
            reopened
                .chat_run(&run.id)
                .unwrap()
                .unwrap()
                .final_message_id
                .is_none()
        );
        assert!(
            !reopened
                .list_messages(&conversation)
                .unwrap()
                .iter()
                .any(|message| message.content == "uncommitted final answer")
        );
        assert_eq!(reopened.recover_expired_chat_runs().unwrap(), 0);
        reopened
            .connection
            .execute(
                "UPDATE chat_runs SET lease_until='2000-01-01' WHERE id=?1",
                [&run.id],
            )
            .unwrap();
        assert_eq!(reopened.recover_expired_chat_runs().unwrap(), 1);
        assert!(
            reopened
                .chat_run(&run.id)
                .unwrap()
                .unwrap()
                .final_message_id
                .is_none()
        );
    }

    #[test]
    fn checkpoint_transaction_abort_and_cancel_leave_original_boundary_on_reopen() {
        let (_temp, mut store, conversation) = fixture();
        let input = add_history(&store, &conversation);
        let boundary = first_message_id(&store, &conversation);
        let id = super::generate_page_mark(
            &store,
            &conversation,
            &boundary,
            &FakeProvider::new(boundary_reply()),
            "fixture",
            "config",
            "fixture",
            "auto",
        )
        .unwrap();
        let original = store.page_mark_by_id(&id).unwrap().unwrap();
        {
            let transaction = store.begin_write_transaction().unwrap().unwrap();
            store
                .install_page_checkpoint(
                    &conversation,
                    &boundary,
                    &original.summary_node_id,
                    Some(&original),
                )
                .unwrap();
            drop(transaction);
        }
        let reopened = Store::open(&store.path).unwrap();
        assert_eq!(
            reopened.page_mark_by_id(&id).unwrap().unwrap().revision,
            original.revision
        );
        let run = store
            .create_chat_run(&conversation, &input, "checkpoint-cancel", "worker")
            .unwrap();
        store.chat_run_identity = Some(crate::ai::generation::RunIdentity {
            id: run.id.clone(),
            owner: "worker".into(),
            started_at: Instant::now(),
        });
        reopened.cancel_chat_run(&conversation, &run.id).unwrap();
        assert!(
            store
                .install_page_checkpoint(
                    &conversation,
                    &boundary,
                    &original.summary_node_id,
                    Some(&original)
                )
                .is_err()
        );
        assert_eq!(
            reopened.page_mark_by_id(&id).unwrap().unwrap().revision,
            original.revision
        );
        assert_eq!(
            reopened.message_content(&input).unwrap().as_deref(),
            Some("当前问题必须原样保留")
        );
    }

    #[test]
    fn same_boundary_checkpoint_rejects_late_candidate_and_human_edit() {
        let (_temp, store, conversation) = fixture();
        add_history(&store, &conversation);
        let boundary = first_message_id(&store, &conversation);
        let id = super::generate_page_mark(
            &store,
            &conversation,
            &boundary,
            &FakeProvider::new(boundary_reply()),
            "fixture",
            "config",
            "gpt-4o",
            "auto",
        )
        .unwrap();
        let original = store.page_mark_by_id(&id).unwrap().unwrap();
        let installed = store
            .install_page_checkpoint(
                &conversation,
                &boundary,
                &original.summary_node_id,
                Some(&original),
            )
            .unwrap();
        assert_eq!(installed, id);
        let current = store.page_mark_by_id(&id).unwrap().unwrap();
        assert_eq!(current.revision, original.revision + 1);
        assert!(
            store
                .install_page_checkpoint(
                    &conversation,
                    &boundary,
                    &original.summary_node_id,
                    Some(&original)
                )
                .is_err()
        );
        store
            .save_page_mark_override(&id, &boundary_reply().content)
            .unwrap();
        assert!(
            store
                .install_page_checkpoint(
                    &conversation,
                    &boundary,
                    &original.summary_node_id,
                    Some(&current)
                )
                .is_err()
        );
        assert!(
            store
                .page_mark_by_id(&id)
                .unwrap()
                .unwrap()
                .override_json
                .is_some()
        );
        let provider = FakeProvider::new(boundary_reply());
        let mut messages =
            crate::ai::memory::prepare_uncompressed_context(&conversation, &store).unwrap();
        let before: Vec<_> = messages
            .iter()
            .map(|message| message.content.clone())
            .collect();
        super::apply_summary(
            &store,
            &conversation,
            &provider,
            "fixture",
            "config",
            "gpt-4o",
            1,
            &mut messages,
        )
        .unwrap();
        assert_eq!(provider.requests.get(), 0);
        assert_eq!(
            before,
            messages
                .iter()
                .map(|message| message.content.clone())
                .collect::<Vec<_>>()
        );
    }

    fn first_message_id(store: &Store, conversation: &str) -> String {
        store
            .list_messages(conversation)
            .unwrap()
            .first()
            .unwrap()
            .id
            .clone()
    }

    fn boundary_reply() -> AiReply {
        AiReply::text(
            json!({
                "goals":["整理任务"],"constraints":["不修改原文"],
                "facts":["历史背景已归档为派生摘要"],
                "decisions":["先审阅再执行"],"unfinished":["方案等待审阅"]
            })
            .to_string(),
        )
    }

    #[test]
    fn manual_page_mark_skips_boundary_and_injects_summary() {
        let (_temp, store, conversation) = fixture();
        add_history(&store, &conversation);
        let boundary = first_message_id(&store, &conversation);
        let full_history: usize = store
            .list_messages(&conversation)
            .unwrap()
            .iter()
            .map(|m| m.content.chars().count())
            .sum();
        let mark_id = super::generate_page_mark(
            &store,
            &conversation,
            &boundary,
            &FakeProvider::new(boundary_reply()),
            "fixture",
            "config",
            "gpt-4o",
            "manual",
        )
        .unwrap();
        let mark = store.page_mark_by_id(&mark_id).unwrap().unwrap();
        assert!(mark.active);
        assert_eq!(mark.kind, "manual");

        let context =
            crate::ai::memory::prepare_uncompressed_context(&conversation, &store).unwrap();
        let texts: Vec<&str> = context.iter().map(|m| m.content.as_str()).collect();
        let summary_message = texts
            .iter()
            .find(|t| t.contains("已翻篇的历史摘要"))
            .expect("翻篇摘要应注入装配");
        assert!(
            summary_message.contains(boundary.as_str()),
            "摘要应标注覆盖边界"
        );
        // 边界前原文确定性跳过；边界后消息完整保留。
        assert!(texts.iter().all(|t| !t.contains("historical background")));
        assert!(
            texts.iter().any(|t| t.contains("保留最近完整交换")),
            "边界后原文必须保留"
        );
        let context_chars: usize = texts.iter().map(|t| t.chars().count()).sum();
        assert!(context_chars < full_history / 2, "翻篇后装配体积应显著下降");
    }

    #[test]
    fn boundary_at_tail_is_rejected() {
        let (_temp, store, conversation) = fixture();
        let last = add_history(&store, &conversation);
        let error = super::generate_page_mark(
            &store,
            &conversation,
            &last,
            &FakeProvider::new(boundary_reply()),
            "fixture",
            "config",
            "gpt-4o",
            "manual",
        )
        .unwrap_err();
        assert!(error.to_string().contains("不吞最新一轮"));
    }

    #[test]
    fn override_edit_updates_render_and_rejects_invalid_body() {
        let (_temp, store, conversation) = fixture();
        add_history(&store, &conversation);
        let mark_id = super::generate_page_mark(
            &store,
            &conversation,
            &first_message_id(&store, &conversation),
            &FakeProvider::new(boundary_reply()),
            "fixture",
            "config",
            "gpt-4o",
            "manual",
        )
        .unwrap();

        let invalid = r#"{"goals":[],"constraints":[],"facts":[],"decisions":[],"unfinished":[]}"#;
        assert!(
            store.save_page_mark_override(&mark_id, invalid).is_err(),
            "空摘要必须被校验挡下"
        );
        assert!(store.save_page_mark_override(&mark_id, "not json").is_err());

        let edited = json!({
            "goals":["编辑后的目标"],"constraints":["不修改原文"],"facts":[],
            "decisions":[],"unfinished":["方案等待审阅"]
        })
        .to_string();
        store.save_page_mark_override(&mark_id, &edited).unwrap();
        let mark = store.page_mark_by_id(&mark_id).unwrap().unwrap();
        let (text, body_json) = super::render_mark_text(&store, &mark).unwrap();
        assert!(text.contains("编辑后的目标"), "预览渲染应使用用户编辑版");
        assert!(text.contains("summary_id"), "覆盖注记必须随摘要注入");
        let reparsed: super::SummaryBody = serde_json::from_str(&body_json).unwrap();
        assert_eq!(reparsed.goals, vec!["编辑后的目标".to_string()]);
    }

    #[test]
    fn undo_restores_full_history_wiring() {
        let (_temp, store, conversation) = fixture();
        add_history(&store, &conversation);
        let mark_id = super::generate_page_mark(
            &store,
            &conversation,
            &first_message_id(&store, &conversation),
            &FakeProvider::new(boundary_reply()),
            "fixture",
            "config",
            "gpt-4o",
            "manual",
        )
        .unwrap();
        store.set_page_mark_active(&mark_id, false).unwrap();
        assert!(store.active_page_mark(&conversation).unwrap().is_none());
        let context =
            crate::ai::memory::prepare_uncompressed_context(&conversation, &store).unwrap();
        assert!(
            context
                .iter()
                .any(|m| m.content.contains("historical background")),
            "撤销翻篇后原文必须完整回到装配"
        );
    }

    #[test]
    fn auto_marks_keep_only_latest_per_topic() {
        let (_temp, store, conversation) = fixture();
        add_history(&store, &conversation);
        let messages = store.list_messages(&conversation).unwrap();
        let first = messages[0].id.clone();
        let second = messages[1].id.clone();
        let provider = || FakeProvider::new(boundary_reply());
        let old = super::generate_page_mark(
            &store,
            &conversation,
            &first,
            &provider(),
            "fixture",
            "config",
            "gpt-4o",
            "auto",
        )
        .unwrap();
        let new = super::generate_page_mark(
            &store,
            &conversation,
            &second,
            &provider(),
            "fixture",
            "config",
            "gpt-4o",
            "auto",
        )
        .unwrap();
        assert_ne!(old, new);
        assert!(
            !store.page_mark_by_id(&old).unwrap().unwrap().active,
            "旧 auto 必须失活（每话题只留最新一份）"
        );
        assert!(store.page_mark_by_id(&new).unwrap().unwrap().active);
        // 同一边界重复翻篇要被显式拒绝，不静默重建。
        let error = super::generate_page_mark(
            &store,
            &conversation,
            &second,
            &provider(),
            "fixture",
            "config",
            "gpt-4o",
            "auto",
        )
        .unwrap_err();
        assert!(error.to_string().contains("已存在翻篇标记"));
    }

    #[test]
    fn stale_boundary_falls_back_to_full_history() {
        let (_temp, mut store, conversation) = fixture();
        add_history(&store, &conversation);
        let mark_id = super::generate_page_mark(
            &store,
            &conversation,
            &first_message_id(&store, &conversation),
            &FakeProvider::new(boundary_reply()),
            "fixture",
            "config",
            "gpt-4o",
            "manual",
        )
        .unwrap();
        // 直接改库模拟边界消息在别的设备被删除的跨端事实。
        store
            .connection
            .execute(
                "UPDATE conversation_page_marks SET boundary_message_id='deleted-msg' WHERE id=?1",
                [&mark_id],
            )
            .unwrap();
        // 生效标记失效必须显式落事件。挂上真实的 chat run 身份后断言事件表。
        let input_id = {
            let messages = store.list_messages(&conversation).unwrap();
            messages
                .iter()
                .rev()
                .find(|m| m.role == "user")
                .unwrap()
                .id
                .clone()
        };
        let run = store
            .create_chat_run(
                &conversation,
                &input_id,
                "stale-mark-drill",
                "fixture-owner",
            )
            .unwrap();
        store.capture_prompt_bundle("chat_run", &run.id).unwrap();
        store.chat_run_identity = Some(crate::ai::generation::RunIdentity {
            id: run.id.clone(),
            owner: "fixture-owner".into(),
            started_at: std::time::Instant::now(),
        });
        let context =
            crate::ai::memory::prepare_uncompressed_context(&conversation, &store).unwrap();
        assert!(
            context
                .iter()
                .any(|m| m.content.contains("historical background")),
            "边界失效必须退回全原文"
        );
        assert!(
            !context
                .iter()
                .any(|m| m.content.contains("已翻篇的历史摘要")),
            "失效标记的摘要不得再注入"
        );
        crate::ai::memory::prepare_uncompressed_context(&conversation, &store).unwrap();
        let stale_events: i64 = store
            .connection
            .query_row(
                "SELECT COUNT(*) FROM chat_run_events WHERE run_id=?1 AND kind='page_mark_stale'",
                [&run.id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(stale_events >= 1, "失效必须显式落事件，不静默");
    }

    #[test]
    fn apply_summary_targets_only_current_page_after_mark() {
        check_current_page(false);
    }

    #[test]
    fn manual_override_survives_persistent_automatic_suffix_and_reopen() {
        check_current_page(true);
    }

    fn check_current_page(manual: bool) {
        let (_temp, store, conversation) = fixture();
        add_history(&store, &conversation);
        let boundary = first_message_id(&store, &conversation);
        let mark_id = super::generate_page_mark(
            &store,
            &conversation,
            &boundary,
            &FakeProvider::new(boundary_reply()),
            "fixture",
            "config",
            "gpt-4o",
            "auto",
        )
        .unwrap();
        assert!(store.page_mark_by_id(&mark_id).unwrap().unwrap().active);
        if manual {
            let mut body: SummaryBody = serde_json::from_str(&boundary_reply().content).unwrap();
            body.constraints = vec!["人工限定：只在周五处理，不得自动改写".into()];
            store
                .save_page_mark_override(&mark_id, &serde_json::to_string(&body).unwrap())
                .unwrap();
        }
        // 标记生效后第二篇增长：complete_originals 守护不应挡住新篇摘要。
        store
            .send_message(
                &conversation,
                "user",
                &"new page growth ".repeat(3000),
                None,
            )
            .unwrap();
        store
            .send_message(&conversation, "assistant", "新篇答复", None)
            .unwrap();
        store
            .send_message(
                &conversation,
                "user",
                &"new page growth 2 ".repeat(3000),
                None,
            )
            .unwrap();
        store
            .send_message(&conversation, "assistant", "新篇第二轮答复", None)
            .unwrap();
        store
            .send_message(&conversation, "user", "新篇当前问题", None)
            .unwrap();
        let provider = FakeProvider::new(boundary_reply());
        let mut messages =
            crate::ai::memory::prepare_uncompressed_context(&conversation, &store).unwrap();
        let progress = super::apply_summary(
            &store,
            &conversation,
            &provider,
            "fixture",
            "config",
            "gpt-4o",
            4000,
            &mut messages,
        )
        .unwrap();
        assert!(!progress.failed && provider.requests.get() >= 1);
        let latest = store.active_page_mark(&conversation).unwrap().unwrap();
        assert_ne!(latest.id, mark_id);
        let root = store
            .summary_node_by_id(&conversation, &latest.summary_node_id)
            .unwrap()
            .unwrap();
        assert_eq!(root.spans.first().unwrap().message_id, boundary);
        assert_eq!(
            root.spans.last().unwrap().message_id,
            latest.boundary_message_id
        );
        let fresh = crate::ai::memory::prepare_uncompressed_context(&conversation, &store).unwrap();
        assert_eq!(
            fresh
                .iter()
                .filter(|m| m.segment.purpose == SegmentPurpose::Summary)
                .count(),
            1
        );
        let previous_answer = store
            .list_messages(&conversation)
            .unwrap()
            .into_iter()
            .find(|message| message.content == "新篇第二轮答复")
            .unwrap();
        assert!(
            root.spans
                .iter()
                .any(|span| span.message_id == previous_answer.id)
        );
        assert_eq!(
            store
                .message_content(&previous_answer.id)
                .unwrap()
                .as_deref(),
            Some("新篇第二轮答复")
        );
        assert!(fresh.iter().any(|m| m.content == "新篇当前问题"));
        if manual {
            assert_eq!(root.protected.len(), 1);
            assert!(fresh.iter().any(|message| {
                message
                    .content
                    .contains("人工限定：只在周五处理，不得自动改写")
            }));
            let reopened = Store::open(&store.path).unwrap();
            let restored =
                crate::ai::memory::prepare_uncompressed_context(&conversation, &reopened).unwrap();
            assert!(restored.iter().any(|message| {
                message
                    .content
                    .contains("人工限定：只在周五处理，不得自动改写")
            }));
            reopened
                .save_page_mark_override(
                    &mark_id,
                    &serde_json::to_string(&root.protected[0].body).unwrap(),
                )
                .unwrap();
            assert!(
                reopened
                    .summary_node_by_id(&conversation, &root.id)
                    .is_err()
            );
            reopened
                .save_page_mark_override(&mark_id, &boundary_reply().content)
                .unwrap();
            assert!(
                reopened
                    .summary_node_by_id(&conversation, &root.id)
                    .is_err()
            );
            let history = reopened.list_messages(&conversation).unwrap();
            let end = history
                .iter()
                .position(|message| message.id == latest.boundary_message_id)
                .unwrap()
                + 1;
            let mut builder = Builder {
                store: &reopened,
                conversation: &conversation,
                provider: &provider,
                provider_name: "fixture",
                provider_basis: "config",
                model: "gpt-4o",
                started: Instant::now(),
                requests: 0,
                cache_hits: 0,
            };
            let rebuilt = builder.rebuild_prefix(&latest, &history[..end]).unwrap();
            assert_eq!(rebuilt.protected.len(), 1);
            assert_eq!(
                rebuilt.protected[0].body,
                serde_json::from_str::<SummaryBody>(&boundary_reply().content).unwrap()
            );
            reopened
                .install_page_checkpoint(
                    &conversation,
                    &latest.boundary_message_id,
                    &rebuilt.id,
                    Some(&latest),
                )
                .unwrap();
            reopened.set_page_mark_active(&mark_id, false).unwrap();
            assert!(reopened.active_page_mark(&conversation).unwrap().is_none());
            assert!(
                reopened
                    .summary_node_by_id(&conversation, &rebuilt.id)
                    .is_err()
            );
            assert!(
                reopened
                    .install_page_checkpoint(
                        &conversation,
                        &latest.boundary_message_id,
                        &rebuilt.id,
                        None,
                    )
                    .is_err()
            );
        }
        assert_eq!(
            messages
                .iter()
                .filter(|m| m.segment.purpose == SegmentPurpose::Summary)
                .count(),
            1
        );
    }

    #[test]
    fn partial_or_unrenderable_mark_never_hides_originals() {
        let (_temp, store, conversation) = fixture();
        add_history(&store, &conversation);
        let history = store.list_messages(&conversation).unwrap();
        let id = generate_page_mark(
            &store,
            &conversation,
            &history[0].id,
            &FakeProvider::new(good_reply()),
            "fixture",
            "config",
            "gpt-4o",
            "auto",
        )
        .unwrap();
        for (field, value) in [
            ("boundary_message_id", history[1].id.as_str()),
            ("summary_node_id", "missing-node"),
        ] {
            store
                .connection
                .execute(
                    &format!("UPDATE conversation_page_marks SET {field}=?1 WHERE id=?2"),
                    [value, &id],
                )
                .unwrap();
            let mounted =
                crate::ai::memory::prepare_uncompressed_context(&conversation, &store).unwrap();
            assert_eq!(
                mounted
                    .iter()
                    .filter(|m| m.segment.purpose == SegmentPurpose::History)
                    .map(|m| &m.content)
                    .collect::<Vec<_>>(),
                history.iter().map(|m| &m.content).collect::<Vec<_>>()
            );
            assert!(
                !mounted
                    .iter()
                    .any(|m| m.segment.purpose == SegmentPurpose::Summary)
            );
        }
    }
}

mod history_requests;

mod coverage_integrity;

mod diagnostics;

#[test]
fn knowledge_policy_separates_new_summary_trees_and_preserves_historical_marks() {
    let (_dir, store, conversation) = fixture();
    add_history(&store, &conversation);
    let history = store.list_messages(&conversation).unwrap();
    let boundary = history[1].id.clone();
    let provider = FakeProvider::new(good_reply());
    let old = generate_page_mark(
        &store,
        &conversation,
        &boundary,
        &provider,
        "fixture",
        "config",
        "gpt-4o",
        "manual",
    )
    .unwrap();
    let old_count = provider.requests.get();
    assert!(old_count > 0);
    store.set_knowledge_language("en", 0).unwrap();
    let new = generate_page_mark(
        &store,
        &conversation,
        &history[3].id,
        &provider,
        "fixture",
        "config",
        "gpt-4o",
        "manual",
    )
    .unwrap();
    assert_ne!(old, new);
    assert!(provider.requests.get() > old_count);
    let strategies: i64 = store
        .connection
        .query_row(
            "SELECT COUNT(DISTINCT strategy) FROM chat_summary_nodes WHERE conversation_id=?1",
            [&conversation],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(strategies, 2);
    let mixed: i64 = store.connection.query_row("SELECT COUNT(*) FROM chat_summary_nodes p,json_each(p.children_json) c JOIN chat_summary_nodes child ON child.id=c.value WHERE p.strategy<>child.strategy",[],|r|r.get(0)).unwrap();
    assert_eq!(mixed, 0);
    let marks: i64 = store
        .connection
        .query_row(
            "SELECT COUNT(*) FROM conversation_page_marks WHERE conversation_id=?1",
            [&conversation],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(marks, 2);
}
