use super::*;

use super::*;
use crate::ai::provider::AiReply;
use crate::ai::tool::ToolSpec;
use crate::event::NewEvent;
use crate::storage::Store;
use std::time::{SystemTime, UNIX_EPOCH};

fn temporary_database() -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "elsewhen-user-model-test-{}.db",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

struct AnalysisStub(&'static str);

impl crate::ai::provider::AiProvider for AnalysisStub {
    fn generate_reply_with_tools(
        &self,
        _: Vec<ContextMessage>,
        tools: Option<&[ToolSpec]>,
    ) -> Result<AiReply> {
        assert!(tools.is_none());
        Ok(AiReply::text(self.0))
    }
}

fn reply(people: &[&str], projects: &[&str]) -> String {
    format!(
        r#"{{"schema_version":"event-analysis-v3","recordable":true,"kind":"event","event_type":"note","confidence":0.9,"summary":"s","clarifications":[],"people":{p},"projects":{q},"activities":[],"follow_ups":[]}}"#,
        p = serde_json::to_string(people).unwrap(),
        q = serde_json::to_string(projects).unwrap(),
    )
}

fn page_for_test(store: &Store, kind: &str, title: &str) {
    let slug = crate::wiki::slugify(title);
    store
        .upsert_wiki_page(
            &crate::storage::WikiPageDraft {
                slug,
                kind: kind.to_string(),
                title: title.to_string(),
                summary: String::new(),
                content_md: format!("# {title}"),
                tags: vec![],
                source_event_ids: vec![],
                status: "active".to_string(),
                reason: "test".to_string(),
                source_url: None,
            },
            crate::storage::ContentPolicy::Always,
        )
        .unwrap();
}

#[test]
fn annotated_pair_auto_upserts_without_draft_card() {
    let path = temporary_database();
    let store = Store::open(&path).unwrap();
    page_for_test(&store, "person", "李四");
    let slug = crate::wiki::slugify("网站改版");
    page_for_test(&store, "topic", "网站改版");
    let _ = slug;
    // @/# 双标注：权威组合，页面齐备 → 直接增量入库
    store
        .insert_event(NewEvent::now("@李四 负责 #网站改版 上线了"))
        .unwrap();
    let provider = AnalysisStub(Box::leak(reply(&["李四"], &["网站改版"]).into_boxed_str()));
    assert_eq!(process_analysis_queue(&store, &provider).unwrap(), 1);
    let relations = store.list_relations().unwrap();
    let stats = store.analysis_job_stats().unwrap();
    eprintln!("DEBUG stats={stats:?} relations={relations:?}");
    {
        let mut stmt = store
            .connection
            .prepare("SELECT event_id, COALESCE(last_error,'') FROM analysis_jobs")
            .unwrap();
        let errs: Vec<(String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(|x| x.unwrap())
            .collect();
        eprintln!("DEBUG jobs={errs:?}");
    }
    assert_eq!(relations.len(), 1, "标注组合应自动入库");
    assert_eq!(relations[0].from_slug, crate::wiki::slugify("李四"));
    assert_eq!(relations[0].to_slug, crate::wiki::slugify("网站改版"));
    assert_eq!(relations[0].confidence, 4);
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn chat_rule_check_uses_only_the_bound_answer_and_actual_channel_capacity() {
    struct Limited;
    impl crate::ai::provider::AiProvider for Limited {
        fn fits_request(&self, messages: &[ContextMessage]) -> Result<bool> {
            let page: serde_json::Value = serde_json::from_str(&messages.last().unwrap().content)?;
            Ok(page["end"].as_u64().unwrap() <= 200)
        }
        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            _: Option<&[ToolSpec]>,
        ) -> Result<AiReply> {
            let page: serde_json::Value = serde_json::from_str(&messages.last().unwrap().content)?;
            assert_eq!(page["total"], 3000);
            assert_eq!(page["end"], 150);
            assert_eq!(
                page["first_answer_excerpt"],
                format!("批准{}", "首".repeat(148))
            );
            assert_eq!(
                page["body_hash"],
                crate::storage::knowledge::content_hash(&format!("批准{}", "首".repeat(2998)))
            );
            Ok(AiReply::text(
                r#"{"applicable":true,"finding":{"stance":"conflicts","condition":"须核实后批准","rule_quote":"原文","answer_quote":"批准"}}"#,
            ))
        }
    }
    let path = temporary_database();
    let store = Store::open(&path).unwrap();
    let id = store
        .add_rule("规则原文", crate::storage::RuleStatus::Active, None)
        .unwrap();
    store
        .set_rule_trigger(&id, None, Some(&["测试".to_owned()]), false)
        .unwrap();
    let conv = store.create_conversation(None, None).unwrap();
    let input = store.send_message(&conv, "user", "测试", None).unwrap();
    let run = store
        .create_chat_run(&conv, &input, "key", "owner")
        .unwrap();
    store
        .finish_chat_run(
            &run.id,
            "owner",
            "completed",
            Some(&format!("批准{}", "首".repeat(2998))),
            None,
        )
        .unwrap();
    store
        .send_message(&conv, "user", "另一个话题", None)
        .unwrap();
    for response in [
        r#"{"applicable":true,"finding":{"stance":"conflicts","condition":"核对","rule_quote":"伪造原文","answer_quote":"批准"}}"#,
        r#"{"applicable":true,"finding":{"stance":"supports","condition":"核对","rule_quote":"原文","answer_quote":"首首"}}"#,
    ] {
        assert_eq!(
            process_chat_rule_check_queue(&store, &AnalysisStub(response)).unwrap(),
            0
        );
        assert!(store.pending_chat_hits(1).unwrap().is_empty());
        // Each malformed-reply case starts at the same checkpoint.
        store
            .connection
            .execute(
                "UPDATE chat_rule_hits SET retry_after=NULL,page_failures=0",
                [],
            )
            .unwrap();
        assert_eq!(store.pending_chat_hits(1).unwrap()[0].read_chars, 0);
    }
    assert_eq!(process_chat_rule_check_queue(&store, &Limited).unwrap(), 1);
    let stored: String = store
        .connection
        .query_row(
            "SELECT finding_json FROM chat_rule_page_evidence",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let finding: serde_json::Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(
        finding["rule"],
        serde_json::json!({"start":2,"end":4,"quote":"原文"})
    );
    assert_eq!(
        finding["answer"],
        serde_json::json!({"start":0,"end":2,"quote":"批准"})
    );
    let hit_id: String = store
        .connection
        .query_row("SELECT hit_id FROM chat_rule_page_evidence", [], |r| {
            r.get(0)
        })
        .unwrap();
    let prior = store.prior_rule_findings(&hit_id).unwrap();
    assert_eq!(prior.len(), 1);
    assert_eq!(prior[0]["finding"], finding);
    store
        .connection
        .execute("UPDATE rules SET content='更新后的依据' WHERE id=?1", [id])
        .unwrap();
    assert!(store.prior_rule_findings(&hit_id).unwrap().is_empty());
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn long_rule_progress_resumes_after_reopen_and_rejects_duplicate_page() {
    let path = temporary_database();
    let store = Store::open(&path).unwrap();
    let id = store
        .add_rule(&"长".repeat(9100), crate::storage::RuleStatus::Active, None)
        .unwrap();
    store
        .set_rule_trigger(&id, None, Some(&["匹配".into()]), false)
        .unwrap();
    let conv = store.create_conversation(None, None).unwrap();
    let input = store.send_message(&conv, "user", "匹配", None).unwrap();
    store
        .screen_chat_message(&conv, &input, "匹配", None)
        .unwrap();
    let first = store.pending_chat_hits(1).unwrap().pop().unwrap();
    let good = AnalysisStub(r#"{"applicable":true,"confidence":0.8}"#);
    let unrelated = AnalysisStub(r#"{"applicable":false}"#);
    assert_eq!(
        process_chat_rule_check_queue_bounded(&store, &good, 1).unwrap(),
        1
    );
    assert!(
        !store
            .record_chat_rule_page(&first, 4096, 0, false, None, None, &[])
            .unwrap()
    );
    drop(store);
    let store = Store::open(&path).unwrap();
    for offset in [4096, 8192] {
        assert_eq!(store.pending_chat_hits(1).unwrap()[0].read_chars, offset);
        assert_eq!(store.recent_chat_rule_hits(1).unwrap()[0].status, "pending");
        assert_eq!(
            process_chat_rule_check_queue_bounded(&store, &unrelated, 1).unwrap(),
            1
        );
    }
    assert!(store.pending_chat_hits(1).unwrap().is_empty());
    let evidence:Vec<(i64,i64,bool)>=store.connection.prepare("SELECT start_char,end_char,applicable FROM chat_rule_page_evidence WHERE hit_id=?1 ORDER BY start_char").unwrap().query_map([&first.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
    assert_eq!(
        evidence,
        vec![(0, 4096, true), (4096, 8192, false), (8192, 9100, false)]
    );
    let result = store.recent_chat_rule_hits(1).unwrap().pop().unwrap();
    assert_eq!(result.status, "applicable");
    assert_eq!(result.confidence, Some(0.8));
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn chat_shadow_queue_judges_pending_hits_and_skips_bad_payloads() {
    let path = temporary_database();
    let store = Store::open(&path).unwrap();
    let rule_id = store
        .add_rule("X 项目联调要留痕", crate::storage::RuleStatus::Active, None)
        .unwrap();
    store
        .connection
        .execute(
            "UPDATE rules SET trigger_keywords=?2 WHERE id=?1",
            rusqlite::params![rule_id, r#"["X项目"]"#],
        )
        .unwrap();
    let conversation = store.create_conversation(None, None).unwrap();
    let message_id = store
        .send_message(&conversation, "user", "今天推进 X项目 联调时踩了个坑", None)
        .unwrap();
    store
        .screen_chat_message(
            &conversation,
            &message_id,
            "今天推进 X项目 联调时踩了个坑",
            None,
        )
        .unwrap();
    assert_eq!(store.pending_chat_hits(10).unwrap().len(), 1);

    // 判定 provider 返回合规 JSON → pending 回填 applicable。
    let good = AnalysisStub(Box::leak(
        r#"{"applicable":true,"confidence":0.9}"#.to_string().into_boxed_str(),
    ));
    assert_eq!(process_chat_rule_check_queue(&store, &good).unwrap(), 1);
    let hits = store.recent_chat_rule_hits(10).unwrap();
    assert_eq!(hits[0].status, "applicable");
    assert_eq!(hits[0].confidence, Some(0.9));

    // 不合规回包（缺 applicable）：该条保持 pending 待下轮重试，不毒化。
    store
        .resolve_chat_hit(&format!("reset-{}", hits[0].id), true, None)
        .ok();
    store
        .connection
        .execute(
            "UPDATE chat_rule_hits SET status='pending',read_chars=0,applicable_seen=0 WHERE id=?1",
            rusqlite::params![hits[0].id],
        )
        .unwrap();
    let bad = AnalysisStub(Box::leak("不是 JSON 的回复".to_string().into_boxed_str()));
    assert_eq!(process_chat_rule_check_queue(&store, &bad).unwrap(), 0);
    assert!(store.pending_chat_hits(10).unwrap().is_empty());
    for _ in 0..2 {
        store
            .connection
            .execute("UPDATE chat_rule_hits SET retry_after='2000-01-01'", [])
            .unwrap();
        assert_eq!(process_chat_rule_check_queue(&store, &bad).unwrap(), 0);
    }
    assert_eq!(store.recent_chat_rule_hits(1).unwrap()[0].status, "gap");

    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn alias_hit_writes_canonical_slug_and_survives_merge_replay() {
    let path = temporary_database();
    let store = Store::open(&path).unwrap();
    // canonical 页「王大山」，分析输出用别名「小王」——归一管道写 canonical
    page_for_test(&store, "person", "王大山");
    store
        .add_entity_alias("person", &crate::wiki::slugify("王大山"), "小王")
        .unwrap();
    page_for_test(&store, "topic", "网站改版");
    store
        .insert_event(NewEvent::now("@小王 把 #网站改版 上线了"))
        .unwrap();
    let provider = AnalysisStub(Box::leak(reply(&["小王"], &["网站改版"]).into_boxed_str()));
    assert_eq!(process_analysis_queue(&store, &provider).unwrap(), 1);
    let relations = store.list_relations().unwrap();
    assert_eq!(relations.len(), 1, "别名命中应自动入库");
    assert_eq!(
        relations[0].from_slug,
        crate::wiki::slugify("王大山"),
        "必须写 canonical"
    );
    assert_eq!(relations[0].confidence, 4);

    // 归并后重放（新事件、同别名）：alias 已迁到目标页 → 边继续写新 canonical，
    // 不复活已合并页、不产生分裂的第二条边。
    page_for_test(&store, "person", "王大山二号");
    store
        .merge_entity(
            "person",
            &crate::wiki::slugify("王大山"),
            &crate::wiki::slugify("王大山二号"),
        )
        .unwrap();
    store
        .insert_event(NewEvent::now("@小王 又推动了 #网站改版 一步"))
        .unwrap();
    let provider2 = AnalysisStub(Box::leak(reply(&["小王"], &["网站改版"]).into_boxed_str()));
    assert_eq!(process_analysis_queue(&store, &provider2).unwrap(), 1);
    let relations = store.list_relations().unwrap();
    assert_eq!(relations.len(), 1, "重放不得另立第二条边");
    assert_eq!(
        relations[0].from_slug,
        crate::wiki::slugify("王大山二号"),
        "重放边应指向合并后的 canonical"
    );
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn unannotated_or_missing_pages_do_not_auto_upsert() {
    let path = temporary_database();
    let store = Store::open(&path).unwrap();
    page_for_test(&store, "person", "王五");
    page_for_test(&store, "person", "赵六");
    // 无标注：即使页面存在也不自动入库（低置信走草拟）
    store
        .insert_event(NewEvent::now("和王五 赵六 开会聊了网站改版"))
        .unwrap();
    let provider = AnalysisStub(Box::leak(
        reply(&["王五", "赵六"], &["网站改版"]).into_boxed_str(),
    ));
    assert_eq!(process_analysis_queue(&store, &provider).unwrap(), 1);
    assert!(
        store.list_relations().unwrap().is_empty(),
        "未标注组合不得自动入库"
    );
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn rule_review_rechecks_earlier_evidence_and_delivers_once_to_original_input() {
    let path = temporary_database();
    let store = Store::open(&path).unwrap();
    let conv = store.create_conversation(None, None).unwrap();
    for rule in ["一般情况允许直接发布", "未获书面许可时必须等待"] {
        let id = store
            .add_rule(rule, crate::storage::RuleStatus::Active, None)
            .unwrap();
        store.set_rule_trigger(&id, None, None, true).unwrap();
    }
    let input = store
        .send_message(&conv, "user", "发布前应做什么？", None)
        .unwrap();
    let run = store
        .create_chat_run(&conv, &input, "first", "owner")
        .unwrap();
    store
        .finish_chat_run(&run.id, "owner", "completed", Some("直接发布"), None)
        .unwrap();
    let answer = store
        .chat_run(&run.id)
        .unwrap()
        .unwrap()
        .final_message_id
        .unwrap();
    store
        .send_message(&conv, "user", "今天的第二个问题", None)
        .unwrap();
    for (stance, quote) in [
        ("supports", "一般情况允许直接发布"),
        ("conflicts", "未获书面许可时必须等待"),
    ] {
        let response = serde_json::json!({"applicable":true,"finding":{"stance":stance,"condition":"需考虑许可","rule_quote":quote,"answer_quote":"直接发布"}});
        struct Page(String);
        impl crate::ai::provider::AiProvider for Page {
            fn generate_reply_with_tools(
                &self,
                _: Vec<ContextMessage>,
                _: Option<&[ToolSpec]>,
            ) -> Result<AiReply> {
                Ok(AiReply::text(&self.0))
            }
        }
        assert_eq!(
            process_chat_rule_check_queue_bounded(&store, &Page(response.to_string()), 1).unwrap(),
            1
        );
    }
    drop(store);
    let store = Store::open(&path).unwrap();
    let (orphan, old_token) = store.next_rule_review().unwrap().unwrap();
    assert_eq!(orphan.findings.len(), 2);
    assert!(store.next_rule_review().unwrap().is_none());
    store
        .connection
        .execute("UPDATE chat_rule_reviews SET lease_until='2000-01-01'", [])
        .unwrap();
    assert!(
        !store
            .finish_rule_review(&orphan, &old_token, "confirmed", "obsolete", None)
            .unwrap()
    );
    struct Relationships;
    impl crate::ai::provider::AiProvider for Relationships {
        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            _: Option<&[ToolSpec]>,
        ) -> Result<AiReply> {
            let body = &messages.last().unwrap().content;
            assert!(
                body.contains("一般情况允许直接发布") && body.contains("未获书面许可时必须等待")
            );
            Ok(AiReply::text(
                r#"{"reviewed":[0,1],"status":"correction","citations":[0,1],"message":"更正：发布前请取得书面许可。"}"#,
            ))
        }
    }
    assert_eq!(
        process_chat_rule_check_queue_bounded(&store, &Relationships, 1).unwrap(),
        1
    );
    assert_eq!(
        process_chat_rule_check_queue_bounded(&store, &Relationships, 1).unwrap(),
        0
    );
    let (text,reference,link):(String,String,String)=store.connection.query_row("SELECT m.content,m.ref,l.input_message_id
        FROM chat_rule_reviews t JOIN messages m ON m.id=t.response_id JOIN message_response_links l ON l.message_id=m.id WHERE t.status='correction'",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert!(text.contains("更正") && text.contains("未获书面许可时必须等待"));
    assert_eq!(reference, answer);
    assert_eq!(link, input);
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn rule_review_rule_change_during_publication_invalidates_result() {
    let path = temporary_database();
    let store = Store::open(&path).unwrap();
    let conv = store.create_conversation(None, None).unwrap();
    let id = store
        .add_rule("首条", crate::storage::RuleStatus::Active, None)
        .unwrap();
    let query = "请核对是否符合规则";
    let input = store.send_message(&conv, "user", query, None).unwrap();
    let run = store
        .create_chat_run(&conv, &input, "key", "owner")
        .unwrap();
    store
        .finish_chat_run(&run.id, "owner", "completed", Some("核验中"), None)
        .unwrap();
    assert_eq!(
        process_chat_rule_check_queue_bounded(&store, &AnalysisStub(r#"{"applicable":false}"#), 1)
            .unwrap(),
        1
    );
    let (before, lease) = store.next_rule_review().unwrap().unwrap();
    assert!(!before.stale && before.gaps.is_empty());
    store.delete_rule(&id).unwrap();
    store
        .add_rule("新增必查", crate::storage::RuleStatus::Active, None)
        .unwrap();
    assert!(
        !store
            .finish_rule_review(&before, &lease, "confirmed", "obsolete", Some("不应发布"))
            .unwrap()
    );
    let (updated, lease) = store.next_rule_review().unwrap().unwrap();
    assert!(updated.stale);
    assert!(
        store
            .finish_rule_review(&updated, &lease, "stale", "changed", Some("依据变更"))
            .unwrap()
    );
    assert!(
        store
            .list_messages(&conv)
            .unwrap()
            .iter()
            .all(|m| m.content != "不应发布")
    );
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn rule_review_approval_waits_for_current_version_and_rechecks_before_side_effect() {
    for (action, decision, change_after_claim) in [
        ("create_todo", "accept", false),
        ("create_todo", "accept", true),
        ("import_directory_files", "accept", true),
        ("create_todo", "reject", false),
        ("create_todo", "conflict", false),
        ("create_todo", "regenerate", false),
    ] {
        let path = temporary_database();
        let mut store = Store::open(&path).unwrap();
        store
            .add_rule("待办须核对", crate::storage::RuleStatus::Active, None)
            .unwrap();
        let conv = store.create_conversation(None, None).unwrap();
        let input = store
            .send_message(&conv, "user", "帮我草拟事项", None)
            .unwrap();
        let run = store
            .create_chat_run(&conv, &input, "req", "owner")
            .unwrap();
        store.chat_run_identity = Some(crate::ai::generation::RunIdentity {
            id: run.id.clone(),
            owner: "owner".into(),
            started_at: std::time::Instant::now(),
        });
        let id = store
            .create_pending_action(&conv, action, r#"{"title":"等待审批"}"#)
            .unwrap();
        store.chat_run_identity = None;
        let prior = store
            .chat_proposal("action", &id, Some(&conv))
            .unwrap()
            .unwrap();
        let claim = |p: &crate::storage::approvals::ChatProposal, d: &str| {
            store.claim_chat_proposal("action", &id, Some(&conv), p.version, &p.approval_token, d)
        };
        assert!(claim(&prior, "accept").is_err());
        assert!(
            store
                .chat_decision("action", &id, Some(&conv))
                .unwrap()
                .is_none()
        );
        store
            .finish_chat_run(&run.id, "owner", "completed", Some("请核对草案"), None)
            .unwrap();
        if decision == "reject" {
            claim(&prior, "reject").unwrap();
            assert_eq!(
                store
                    .chat_decision("action", &id, Some(&conv))
                    .unwrap()
                    .unwrap()
                    .status,
                "declined"
            );
        } else {
            assert!(claim(&prior, "accept").is_err());
            let pending = store.pending_chat_hits(1).unwrap();
            assert!(pending[0].review_target().unwrap().contains("等待审批"));
            if decision == "regenerate" {
                let next = store
                    .create_chat_run(&conv, &input, "new answer", "owner")
                    .unwrap();
                store
                    .finish_chat_run(
                        &next.id,
                        "owner",
                        "completed",
                        Some("已改为仅讨论措辞"),
                        None,
                    )
                    .unwrap();
                assert!(claim(&prior, "accept").is_err());
                assert!(
                    store
                        .chat_decision("action", &id, Some(&conv))
                        .unwrap()
                        .is_none()
                );
                continue;
            }
            let judge = if decision == "conflict" {
                AnalysisStub(
                    r#"{"applicable":true,"finding":{"stance":"conflicts","condition":"核对后执行","rule_quote":"待办须核对","answer_quote":"等待审批"}}"#,
                )
            } else {
                AnalysisStub(r#"{"applicable":false}"#)
            };
            assert_eq!(
                process_chat_rule_check_queue_bounded(&store, &judge, 1).unwrap(),
                1
            );
            assert_eq!(
                process_chat_rule_check_queue_bounded(&store, &AnalysisStub(r#"{"reviewed":[0],"status":"correction","citations":[0],"message":"需先核对。"}"#), 1).unwrap(),
                1
            );
            assert!(claim(&prior, "accept").is_err());
            let updated = store
                .chat_proposal("action", &id, Some(&conv))
                .unwrap()
                .unwrap();
            assert!(
                updated.version > prior.version && updated.approval_token != prior.approval_token
            );
            if decision == "conflict" {
                assert!(claim(&updated, "accept").is_err());
                assert!(
                    store
                        .chat_decision("action", &id, Some(&conv))
                        .unwrap()
                        .is_none()
                );
                assert_eq!(
                    store.pending_actions_for_conversation(&conv).unwrap().len(),
                    1
                );
                continue;
            }
            let crate::storage::approvals::ProposalClaim::Ready(p) =
                claim(&updated, "accept").unwrap()
            else {
                panic!("expected new claim");
            };
            if change_after_claim {
                store
                    .add_rule("新增必要条件", crate::storage::RuleStatus::Active, None)
                    .unwrap();
            }
            let result = crate::ai::approval::execute_claimed_proposal(&store, &p).unwrap();
            assert_eq!(
                result.status,
                if change_after_claim {
                    "failed"
                } else {
                    "succeeded"
                }
            );
            assert_eq!(
                store.list_todos(None).unwrap().len(),
                usize::from(!change_after_claim)
            );
        }
        drop(store);
        let _ = std::fs::remove_file(path);
    }
}

#[test]
fn rule_review_delivers_verified_passage_with_unread_range_when_next_page_cannot_fit() {
    struct NoRoom;
    impl crate::ai::provider::AiProvider for NoRoom {
        fn generate_reply_with_tools(
            &self,
            _: Vec<ContextMessage>,
            _: Option<&[ToolSpec]>,
        ) -> Result<AiReply> {
            panic!("over-budget request sent")
        }
        fn fits_request(&self, _: &[ContextMessage]) -> Result<bool> {
            Ok(false)
        }
    }
    let path = temporary_database();
    let store = Store::open(&path).unwrap();
    let conv = store.create_conversation(None, None).unwrap();
    let text = format!("先取得书面许可{}", "续".repeat(8000));
    store
        .add_rule(&text, crate::storage::RuleStatus::Active, None)
        .unwrap();
    let input = store
        .send_message(&conv, "user", "请按规则核对：立即发布", None)
        .unwrap();
    let run = store
        .create_chat_run(&conv, &input, "gap", "owner")
        .unwrap();
    store
        .finish_chat_run(&run.id, "owner", "completed", Some("准备核验"), None)
        .unwrap();
    let page = AnalysisStub(
        r#"{"applicable":true,"finding":{"stance":"conflicts","condition":"发布条件","rule_quote":"先取得书面许可","answer_quote":"立即发布"}}"#,
    );
    assert_eq!(process_rule_pages(&store, &page, 1).unwrap(), (1, false));
    assert_eq!(store.pending_chat_hits(1).unwrap()[0].read_chars, 4096);
    process_rule_pages(&store, &NoRoom, 1).unwrap();
    assert_eq!(process_rule_pages(&store, &NoRoom, 1).unwrap(), (1, true));
    let (status,body):(String,String)=store.connection.query_row("SELECT t.status,m.content FROM chat_rule_reviews t JOIN messages m ON m.id=t.response_id",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(status, "gap");
    assert!(
        body.contains("先取得书面许可")
            && body.contains(&format!("4096..{}", text.chars().count())),
        "{body}"
    );
}
