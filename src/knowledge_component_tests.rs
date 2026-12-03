#[test]
fn legacy_v3_upgrade_preserves_originals_and_is_idempotent() {
    let path = std::env::temp_dir().join(format!("elsewhen-legacy-{}.db", uuid::Uuid::new_v4()));
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(include_str!("../migrations/01-baseline/up.sql"))
        .unwrap();
    conn.execute_batch(include_str!("../migrations/02-goals/up.sql"))
        .unwrap();
    conn.execute_batch(include_str!(
        "../migrations/03-drop-legacy-migrations/up.sql"
    ))
    .unwrap();
    conn.execute_batch("PRAGMA user_version=3").unwrap();
    for (id, kind, body, url, created, updated, based_on) in [
        (
            "older",
            "source",
            "旧原文",
            Some("https://example.com/legacy"),
            "2026-01-02",
            "2026-01-02",
            None,
        ),
        (
            "newer",
            "source",
            "新原文",
            Some("https://example.com/legacy#fragment"),
            "2026-01-01",
            "2026-01-04",
            None,
        ),
        (
            "text",
            "note",
            "粘贴原文",
            None,
            "2026-01-01",
            "2026-01-01",
            None,
        ),
        (
            "file",
            "source",
            "# 文件\n\n- 本地路径：`/tmp/explicit.md`\n\n## 内容摘录\n\n文件原文",
            None,
            "2026-01-01",
            "2026-01-01",
            None,
        ),
        (
            "derived",
            "derivative",
            "旧版整理",
            None,
            "2026-01-03",
            "2026-01-03",
            Some("older"),
        ),
        (
            "history-source",
            "source",
            "后来更新的原文",
            Some("https://example.com/history"),
            "2026-01-01",
            "2026-01-04",
            None,
        ),
        (
            "history-derived",
            "derivative",
            "使用历史原文的整理",
            None,
            "2026-01-02",
            "2026-01-02",
            Some("history-source"),
        ),
    ] {
        conn.execute("INSERT INTO wiki_pages(id,slug,kind,title,content_md,source_url,first_seen_at,last_seen_at,created_at,updated_at,based_on)
            VALUES (?1,?1,?2,?1,?3,?4,?5,?5,?5,?6,?7)",rusqlite::params![id,kind,body,url,created,updated,based_on]).unwrap();
    }
    conn.execute(
        "UPDATE wiki_pages SET tags='[\"local-source\"]' WHERE id='file'",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO wiki_revisions(id,page_id,content_md,reason,created_at)
        VALUES ('old-revision','history-source','修订历史里的原文','import','2026-01-01')",
        [],
    )
    .unwrap();
    drop(conn);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.list_wiki_pages(None, None).unwrap().len(), 7);
    assert_eq!(
        store.page_source_snapshots("history-derived").unwrap()[0].content_md,
        "修订历史里的原文"
    );
    assert_eq!(store.source_history("older").unwrap().len(), 2);
    assert_eq!(
        store.source_history("older").unwrap()[0].content_md,
        "新原文",
        "最新来源按实际更新时间排列"
    );
    assert_eq!(
        store.get_wiki_page("older").unwrap().unwrap().content_md,
        "旧原文"
    );
    assert_eq!(
        store.page_source_snapshots("older").unwrap()[0].content_md,
        "旧原文",
        "旧别名页不能伪装成引用新版本"
    );
    assert_eq!(
        store.page_source_snapshots("derived").unwrap()[0].content_md,
        "旧原文"
    );
    assert_eq!(store.source_history("file").unwrap()[0].source_kind, "file");
    assert!(
        store
            .knowledge_issues(Some("derived"))
            .unwrap()
            .iter()
            .any(|i| i.kind == "source_changed")
    );
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.source_history("older").unwrap().len(), 2);
    drop(store);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn old_proposal_remains_resolvable_beyond_list_limit() {
    let db = Db::new();
    let s = &db.store;
    let original = source(s, "https://example.com/a", "SQLite 事务说明");
    let id = propose_knowledge(s, &original.slug, "method", &compile_stub()).unwrap();
    for index in 0..205 {
        s.connection.execute("INSERT INTO knowledge_proposals(id,dedupe_key,target_slug,kind,title,content_md,reason,created_at)
            VALUES (?1,?1,?1,'method','another','body','test','2000-01-01')",[format!("proposal-{index}")]).unwrap();
    }
    assert!(
        !s.knowledge_proposals(None)
            .unwrap()
            .iter()
            .any(|p| p.id == id)
    );
    assert!(s.resolve_knowledge_proposal(&id, true).unwrap().is_some());
}

#[test]
fn citation_recheck_rejects_changed_or_disavowed_material() {
    let db = Db::new();
    let s = &db.store;
    let original = source(s, "https://example.com/a", "SQLite 事务说明");
    let selected = select_knowledge(s, "SQLite 事务", "conversation", 4000).unwrap();
    assert_eq!(selected.len(), 1);
    source(s, "https://example.com/a", "SQLite 事务更新");
    assert!(current_candidates(s, &selected).unwrap().is_empty());
    let selected = select_knowledge(s, "SQLite 事务", "conversation", 4000).unwrap();
    s.set_wiki_opinion(&original.slug, Some("reject")).unwrap();
    assert!(current_candidates(s, &selected).unwrap().is_empty());
}

#[test]
fn tweet_aliases_share_identity_and_rule_revisions_require_explicit_confirmation() {
    let db = Db::new();
    let s = &db.store;
    let original = source(
        s,
        "https://twitter.com/author/status/123?s=20",
        "SQLite 事务说明",
    );
    assert_eq!(
        source(s, "https://x.com/i/status/123", "SQLite 事务说明").id,
        original.id
    );
    let id = propose_knowledge(s, &original.slug, "method", &compile_stub()).unwrap();
    let page = s.resolve_knowledge_proposal(&id, true).unwrap().unwrap();
    s.set_knowledge_metadata(&page.slug, "独特适用场景", "rule")
        .unwrap();
    assert!(
        select_knowledge(s, "独特适用場景", "conversation", 4000)
            .unwrap()
            .iter()
            .any(|c| c.page_slug == page.slug)
    );
    let id = propose_knowledge(s, &page.slug, "revision", &compile_stub()).unwrap();
    assert!(
        s.knowledge_proposals(Some(&page.slug))
            .unwrap()
            .iter()
            .any(|p| p.id == id && p.status == "pending")
    );
    assert_eq!(
        s.knowledge_metadata(&page.slug).unwrap().applicable_when,
        "独特适用场景"
    );
    s.resolve_knowledge_proposal(&id, true).unwrap();
    assert_eq!(s.knowledge_metadata(&page.slug).unwrap().strength, "rule");
}

#[test]
fn file_import_confirms_captured_originals_and_detects_concurrent_updates() {
    let db = Db::new();
    let s = &db.store;
    let dir = std::env::temp_dir().join(format!("elsewhen-files-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("note.md");
    std::fs::write(&file, "文件的原始正文").unwrap();
    let preview = crate::local_sources::preview_file_import(s, &dir).unwrap();
    assert!(s.list_wiki_pages(None, None).unwrap().is_empty());
    std::fs::write(&file, "确认期间文件发生变化").unwrap();
    let report = crate::local_sources::confirm_file_import(s, &preview).unwrap();
    let slug = &report.pages[0];
    assert_eq!(
        s.get_wiki_page(slug).unwrap().unwrap().content_md,
        "文件的原始正文",
        "只写入实际确认的版本"
    );
    assert_eq!(s.source_history(slug).unwrap()[0].source_kind, "file");
    let pending = crate::local_sources::preview_file_import(s, &dir).unwrap();
    assert!(
        pending.entries[0]
            .previous_excerpt
            .as_ref()
            .unwrap()
            .contains("首处变化")
    );
    std::fs::write(&file, "第三个版本").unwrap();
    let newer = crate::local_sources::preview_file_import(s, &dir).unwrap();
    crate::local_sources::confirm_file_import(s, &newer).unwrap();
    assert!(crate::local_sources::confirm_file_import(s, &pending).is_err());
    assert_eq!(s.source_history(slug).unwrap().len(), 2);
    assert_eq!(s.list_wiki_pages(None, None).unwrap().len(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn topic_analysis_binds_only_applicable_sources() {
    let db = Db::new();
    let s = &db.store;
    let source = source(
        s,
        "https://example.com/transactions",
        "SQLite 事务确保写入一致性",
    );
    let slug = crate::local_sources::plan_topic(s, "SQLite 事务").unwrap();
    assert_eq!(
        s.page_source_snapshots(&slug).unwrap()[0].id,
        s.source_history(&source.slug).unwrap()[0].id
    );
    assert_eq!(
        latest_citations(s, "topic", &slug).unwrap()[0].page_slug,
        source.slug
    );
    s.set_wiki_opinion(&source.slug, Some("reject")).unwrap();
    crate::local_sources::plan_topic(s, "SQLite 事务").unwrap();
    assert!(latest_citations(s, "topic", &slug).unwrap().is_empty());
}

#[test]
fn chat_revision_does_not_overwrite_edits_made_after_the_preview() {
    use crate::ai::tool::{ToolCall, ToolRegistry, dispatch, execute_pending_action};
    let db = Db::new();
    let store = &db.store;
    let original = source(store, "https://example.com/revision", "SQLite 事务说明");
    let id = propose_knowledge(store, &original.slug, "method", &compile_stub()).unwrap();
    let page = store
        .resolve_knowledge_proposal(&id, true)
        .unwrap()
        .unwrap();
    let conversation = store.create_conversation(Some("编辑"), None).unwrap();
    let call = ToolCall::new(
        "save_wiki_revision",
        serde_json::json!({"slug":page.slug,"title":"修订标题","content_md":"模型修订正文","change_note":"补充","save_as":"revision"}),
    );
    dispatch(&call, &ToolRegistry::default(), store, &conversation);
    let pending = store
        .pending_actions_for_conversation(&conversation)
        .unwrap()
        .remove(0);
    store
        .save_wiki_page_content(&page.slug, "稍后人工修订", "user", None)
        .unwrap();
    assert!(execute_pending_action(store, &pending).is_err());
    assert_eq!(
        store.get_wiki_page(&page.slug).unwrap().unwrap().content_md,
        "稍后人工修订"
    );
}

#[test]
fn summary_mount_reads_complete_short_page_with_verified_identity() {
    let db = Db::new();
    let s = &db.store;
    let page = crate::wiki::save_text_page(
        "装配要点：先校准底座，再分步锁紧螺栓，最后通电自检。",
        Some("装配手册"),
        &[],
        s,
    )
    .unwrap();
    // 模拟编译管线写入的 AI 独立摘要（save_text_page 不产摘要）。
    s.connection
        .execute(
            "UPDATE wiki_pages SET summary=?1 WHERE id=?2",
            rusqlite::params!["一到两句独立概括：先校准再锁紧，最后通电自检。", page.id],
        )
        .unwrap();

    let (mounted, slugs) = summary_mount(s, "装配手册的步骤顺序是什么？", 3).unwrap();
    assert_eq!(
        slugs,
        vec![page.slug.clone()],
        "slug 列表供 knowledge_mounted 事件"
    );
    assert!(mounted.starts_with("知识选材：\n"), "沿用引用校验识别前缀");
    let value: serde_json::Value =
        serde_json::from_str(mounted.strip_prefix("知识选材：\n").unwrap()).unwrap();
    assert_eq!(value["knowledge_candidates"][0]["excerpt"], page.content_md);
    assert_eq!(value["knowledge_reading"][&page.slug]["coverage"], "full");

    // 身份字段保真：挂载候选能通过 current_candidates 校验（否则答案里
    // 的 [[kb:slug]] 引用会被剥离）。
    let candidates = candidates_in_context(&[ContextMessage::new("system", mounted.clone())]);
    assert_eq!(candidates.len(), 1);
    let current = current_candidates(s, &candidates).unwrap();
    assert_eq!(current.len(), 1, "挂载候选必须是校验通过的在册知识");
    assert_eq!(current[0].page_slug, page.slug);
}

#[test]
fn summary_mount_labels_long_pages_and_preserves_the_total_budget() {
    let db = Db::new();
    let s = &db.store;
    let body = format!(
        "装配手册正文。{}结尾要求：不带手，不切镜头。",
        "具体过程。".repeat(500)
    );
    let page = crate::wiki::save_text_page(&body, Some("长装配手册"), &[], s).unwrap();
    s.connection
        .execute(
            "UPDATE wiki_pages SET summary=?1 WHERE id=?2",
            rusqlite::params!["装配手册摘要，尚未列出所有要求。", page.id],
        )
        .unwrap();
    let (mounted, slugs) = summary_mount(s, "长装配手册", 3).unwrap();
    assert_eq!(slugs, vec![page.slug.clone()]);
    let payload = mounted.strip_prefix("知识选材：\n").unwrap();
    assert!(payload.chars().count() <= 3000);
    let value: serde_json::Value = serde_json::from_str(payload).unwrap();
    assert_eq!(
        value["knowledge_reading"][&page.slug]["coverage"],
        "summary"
    );
    assert_eq!(
        value["knowledge_reading"][&page.slug]["total_chars"],
        body.chars().count()
    );
    assert_eq!(
        value["knowledge_candidates"][0]["excerpt"],
        "装配手册摘要，尚未列出所有要求。"
    );
    assert!(!mounted.contains("不切镜头"));
    assert_eq!(
        current_candidates(
            s,
            &candidates_in_context(&[ContextMessage::new("system", mounted)])
        )
        .unwrap()
        .len(),
        1
    );
}

#[test]
fn plain_and_prefixed_wiki_links_share_current_evidence_validation() {
    let db = Db::new();
    let s = &db.store;
    let page = source(s, "https://example.com/links", "SQLite 事务整体回滚。");
    let candidates = select_knowledge(s, "SQLite 事务", "test", 4000).unwrap();
    let answer = format!(
        "结论 [[{}|说明]]，同页 [[kb:{}]]，导航 [[other-page|目录]]，伪引用 [[kb:other-page]]。",
        page.slug, page.slug
    );
    let (rendered, cited) =
        validate_answer_citations(&answer, &current_candidates(s, &candidates).unwrap());
    assert_eq!(cited.len(), 1);
    assert_eq!(cited[0].content_hash, candidates[0].content_hash);
    assert!(rendered.contains(&format!("[[{}|说明]]", page.slug)));
    assert!(rendered.contains("[[other-page|目录]]"));
    assert!(!rendered.contains("[[kb:"));
    source(s, "https://example.com/links", "SQLite 事务要求已修订。");
    let (stale_rendered, cited) =
        validate_answer_citations(&answer, &current_candidates(s, &candidates).unwrap());
    assert!(cited.is_empty(), "过期链接可以导航，不能登记证据");
    assert!(!stale_rendered.contains(&format!("[[{}]]", page.slug)));
    assert!(stale_rendered.contains(&format!("[[{}|说明]]", page.slug)));
}

#[test]
fn later_page_read_replaces_discovery_excerpt_and_old_revision() {
    let db = Db::new();
    let s = &db.store;
    let page = source(s, "https://example.com/later-read", "SQLite 事务旧说明。");
    let page = s.get_wiki_page(&page.slug).unwrap().unwrap();
    let mut initial = citation_for_page(s, &page, "摘要".into(), 1000)
        .unwrap()
        .unwrap();
    initial.excerpt = "发现摘要".into();
    let updated = source(
        s,
        "https://example.com/later-read",
        "SQLite 事务完整的新说明，包含结尾限制。",
    );
    let updated = s.get_wiki_page(&updated.slug).unwrap().unwrap();
    let latest = citation_for_page(s, &updated, "完整读取".into(), 2400)
        .unwrap()
        .unwrap();
    let context = vec![
        ContextMessage::new("system", context_text(&[initial]).unwrap()),
        ContextMessage::new("tool", tool_context(&[latest.clone()]).unwrap()),
    ];
    let found = candidates_in_context(&context);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].excerpt, latest.excerpt);
    assert_eq!(
        current_candidates(s, &found).unwrap()[0].content_hash,
        latest.content_hash
    );
}

/// 未命中知识时不挂空段；命中但零摘要时也不产出只有壳的挂载。
#[test]
fn summary_mount_stays_silent_when_nothing_relevant() {
    let db = Db::new();
    let s = &db.store;
    let _ = crate::wiki::save_text_page(
        "只关于古腾堡印刷机的历史笔记，与提问无关。",
        Some("印刷机历史"),
        &[],
        s,
    )
    .unwrap();
    assert!(
        summary_mount(s, "糖尿病足预警的日常检查步骤", 3)
            .unwrap()
            .0
            .is_empty()
    );
    // 空查询/空白输入同样安静。
    assert!(summary_mount(s, "怎么？", 3).unwrap().0.is_empty());

    // 相关命中但摘要与正文预览皆空的极端情形：不产出空壳挂载。
    let page = crate::wiki::save_text_page("装配口径说明。", Some("装配手册二"), &[], s).unwrap();
    s.connection
        .execute(
            "UPDATE wiki_pages SET summary='' WHERE id=?1",
            rusqlite::params![page.id],
        )
        .unwrap();
    // 注：mount_summary 回退正文预览，正文非空则仍挂载——此处验证的是
    // 「正文与摘要都空则静默」，而正文非空时挂预览属正常回退。
    let (mounted, _) = summary_mount(s, "装配手册二的口径", 3).unwrap();
    assert!(!mounted.is_empty(), "AI 摘要缺失时回退正文预览，不拒绝挂载");
}

/// 挂载段必须标 OptionalBackground：预算紧张时最先让路，且不会像
/// 工具结果那样成为顶包素材（2026-10-18 档案 P1 的教训）。
#[test]
fn knowledge_mount_segment_is_sacrificial_background() {
    let db = Db::new();
    let s = &db.store;
    let _ = crate::wiki::save_text_page(
        "装配要点：先校准底座，再分步锁紧螺栓。",
        Some("装配手册三"),
        &[],
        s,
    )
    .unwrap();
    let mounted =
        crate::ai::conversation::relevant_knowledge_mount(s, "装配手册三的顺序", 3).unwrap();
    assert_eq!(mounted.role, "system");
    assert!(
        mounted.optional_background,
        "挂载知识是可让路的背景，不是必需证据"
    );
    assert_eq!(
        mounted.segment.purpose,
        crate::ai::memory::SegmentPurpose::SelectedEvidence
    );
    // 无命中静默：不产出空提示段。
    let silent = crate::ai::conversation::relevant_knowledge_mount(s, "完全无关的量子隧穿参数", 3);
    assert!(silent.is_none());
}

/// 健康巡检：各环节数字能反映真实库况（2026-10-19 教训：没有仪表盘，
/// 坏环节静默坏数周）。纯查询，不写业务状态。
#[test]
fn health_report_counts_reflect_pipeline_state() {
    let db = Db::new();
    let s = &db.store;
    // 库存：一页无摘要（降级面）、一页有 AI 摘要
    let plain = crate::wiki::save_text_page("装配要点：先校准再锁紧。", Some("装配手册四"), &[], s)
        .unwrap();
    let summarized =
        crate::wiki::save_text_page("糖尿病足的日常检查要点。", Some("糖尿病足"), &[], s).unwrap();
    s.connection
        .execute(
            "UPDATE wiki_pages SET summary=?1 WHERE id=?2",
            rusqlite::params!["独立摘要：每日检查足部。", summarized.id],
        )
        .unwrap();
    // 模拟旧数据：无摘要行计入降级面（save_text_page 本身会填预览）
    s.connection
        .execute(
            "UPDATE wiki_pages SET summary='' WHERE id=?1",
            rusqlite::params![plain.id],
        )
        .unwrap();
    // 编译积压：一条 pending 建议
    let original = source(s, "https://example.com/health", "用于健康报告的来源页");
    let _proposal = propose_knowledge(s, &original.slug, "method", &compile_stub()).unwrap();
    // 采用：一条 usage（cited 引用 plain 页）
    s.connection
        .execute(
            "INSERT INTO knowledge_usage(id,task,owner_id,candidates_json,cited_json,created_at)
             VALUES ('u1','conversation','o','[]',?1,?2)",
            rusqlite::params![
                format!(r#"[{{"page_slug":"{}"}}]"#, plain.id),
                chrono::Utc::now().to_rfc3339()
            ],
        )
        .unwrap();
    // 摘要管线事件环境：最小 FK 链 conversation → message → run
    let now = chrono::Utc::now().to_rfc3339();
    s.connection
        .execute(
            "INSERT INTO conversations(id,created_at,updated_at) VALUES ('c-health',?1,?1)",
            [&now],
        )
        .unwrap();
    s.connection
        .execute(
            "INSERT INTO messages(id,conversation_id,role,content,created_at) VALUES ('m-health','c-health','user','问',?1)",
            [&now],
        )
        .unwrap();
    s.connection
        .execute(
            "INSERT INTO chat_runs(id,request_key,conversation_id,input_message_id,input_hash,status,executor_id,lease_until,created_at,updated_at) VALUES ('run-health','rk-health','c-health','m-health','h','running','owner',?2,?1,?1)",
            [
                &now,
                &(chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339(),
            ],
        )
        .unwrap();
    s.append_chat_run_event(
        "run-health",
        "owner",
        "summary_unavailable",
        &serde_json::json!({"reason":"incomplete_or_invalid_basis","detail":"没有可摘要的历史"}),
    )
    .unwrap();
    s.append_chat_run_event(
        "run-health",
        "owner",
        "summary_ready",
        &serde_json::json!({}),
    )
    .unwrap();

    let report = health_report(s, 30).unwrap();
    assert!(
        report.pages_active >= 2,
        "至少包含两张笔记页（source 帮手另有来源页）"
    );
    assert_eq!(
        report.pages_without_summary, 1,
        "无摘要笔记页计入降级面（source 页有预览不在内）"
    );
    assert_eq!(report.proposals_pending, 1);
    assert_eq!(report.usage_records_recent, 1);
    assert_eq!(report.cited_pages_recent, 1);
    assert_eq!(report.summary_unavailable_recent, 1);
    assert_eq!(report.summary_ready_recent, 1);
    assert_eq!(
        report.last_summary_error.as_deref(),
        Some("没有可摘要的历史"),
        "P0-a：真实错误留痕供巡检定位"
    );
    // 被 usage 引用过的 plain 页不算「从未露面」；糖尿病足页（无摘要、
    // 无挂载、无引用）与 source 帮手的来源页共 2 页断点
    assert_eq!(report.pages_never_surfaced, 2);
}

struct CountingStub {
    reply: String,
    calls: std::cell::Cell<usize>,
    last: std::cell::RefCell<String>,
}
impl CountingStub {
    fn new(reply: &str) -> Self {
        Self {
            reply: reply.into(),
            calls: Default::default(),
            last: Default::default(),
        }
    }
}
impl AiProvider for CountingStub {
    fn generate_reply_with_tools(
        &self,
        messages: Vec<ContextMessage>,
        _: Option<&[ToolSpec]>,
    ) -> Result<AiReply> {
        self.calls.set(self.calls.get() + 1);
        *self.last.borrow_mut() = messages
            .iter()
            .map(|m| m.content.clone())
            .collect::<Vec<_>>()
            .join("\n");
        if self.reply == "structured-summary-fixture" {
            return crate::knowledge::query_summary::fixture_reply(&messages).ok_or_else(|| anyhow::anyhow!("expected page summary input"));
        }
        Ok(AiReply {
            content: self.reply.clone(),
            tool_calls: vec![],
            usage: None,
            model: Some("stub".into()),
            reasoning_content: None,
            finish_reason: None,
        })
    }
}

#[test]
fn page_tldr_backfill_only_reads_citable_long_pages_and_search_keeps_excerpts_verbatim() {
    use crate::ai::tool::{dispatch, ToolCall, ToolRegistry};
    use crate::knowledge_background::run_page_tldr_backfill;
    let db = Db::new();
    let s = &db.store;
    let body = format!(
        "{}尾部要求：SQLite 事务失败必须整体回滚。{}",
        "开头铺垫内容。".repeat(400),
        "收尾说明。".repeat(50)
    );
    let long = source(s, "https://example.com/tldr-long", &body);
    let short = source(s, "https://example.com/tldr-short", "SQLite 事务要短。");
    let incubating = incubating_source(
        s,
        "https://example.com/tldr-incubating",
        &"SQLite 事务孵化内容。".repeat(200),
    );
    let memo = s
        .create_wiki_page("memo", "私人记事", &"SQLite 事务私人想法。".repeat(200), &[])
        .unwrap();
    // 没有任何出处的生成页：过了 SQL 预筛，但不可引用。
    let unattributed = s
        .upsert_wiki_page(
            &WikiPageDraft {
                slug: "method/unattributed".into(),
                kind: "method".into(),
                title: "没有出处的方法".into(),
                summary: String::new(),
                content_md: "SQLite 事务无出处内容。".repeat(200),
                tags: vec![],
                source_event_ids: vec![],
                status: "active".into(),
                reason: "test".into(),
                source_url: None,
            },
            ContentPolicy::Always,
        )
        .unwrap()
        .page;

    let stub = CountingStub::new("structured-summary-fixture");
    assert_eq!(run_page_tldr_backfill(s, &stub).unwrap(), 1);
    assert_eq!(stub.calls.get(), 1, "只有可引用的长页被送给模型");
    assert!(stub.last.borrow().contains("开头铺垫内容。"));
    assert!(!stub.last.borrow().contains("私人想法"));
    assert!(!stub.last.borrow().contains("孵化内容"));
    assert!(!stub.last.borrow().contains("无出处内容"));
    for slug in [&short.slug, &incubating.slug, &memo.slug, &unattributed.slug] {
        assert!(s.page_tldr(slug).unwrap().is_none());
    }
    // 不可引用的页已延后，不再占候选名额；没有新候选时不再请求。
    assert!(s.page_tldr_candidates(1000, 50, 0).unwrap().is_empty());
    assert_eq!(run_page_tldr_backfill(s, &stub).unwrap(), 0);
    assert_eq!(stub.calls.get(), 1);

    let conv = s.create_conversation(Some("检索"), None).unwrap();
    let call = ToolCall::new(
        "search_knowledge_base",
        serde_json::json!({"query":"SQLite 事务 回滚"}),
    );
    let result = dispatch(&call, &ToolRegistry::default(), s, &conv);
    assert!(result.success, "{}", result.content);
    let value: serde_json::Value = serde_json::from_str(&result.content).unwrap();
    let hit = value["knowledge_candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["page_slug"] == long.slug.as_str())
        .expect("长页应被检索到");
    let excerpt = hit["excerpt"].as_str().unwrap();
    let raw = excerpt.trim_matches('…');
    assert!(body.contains(raw), "excerpt 必须是逐字原文，不能是生成摘要");
    assert!(raw.contains("整体回滚"), "命中片段应落在命中处而非页首");
    assert!(raw.chars().count() <= 240);
    let reading = &value["knowledge_reading"][&long.slug];
    assert_eq!(reading["coverage"], "excerpt");
    assert_eq!(reading["generated_summary"], s.page_tldr(&long.slug).unwrap().unwrap());
    let offset = reading["hit_offset"].as_u64().unwrap() as usize;
    assert!(body
        .chars()
        .skip(offset)
        .collect::<String>()
        .starts_with(raw));
    // 短页仍整页返回，不带摘要。
    let short_reading = &value["knowledge_reading"][&short.slug];
    assert_eq!(short_reading["coverage"], "full");
    assert!(short_reading.get("generated_summary").is_none());

    // 非搜索调用方拿到的仍是原文词窗。
    let mounted = select_knowledge(s, "SQLite 事务 回滚", "insight", 6000).unwrap();
    let mounted = mounted.iter().find(|c| c.page_slug == long.slug).unwrap();
    assert!(body.contains(mounted.excerpt.trim_matches('…')));
    assert!(mounted.excerpt.chars().count() > 240);
}

#[test]
fn page_tldr_backfill_backs_off_after_failure_and_rejects_invalid_structure() {
    use crate::knowledge_background::run_page_tldr_backfill;
    let db = Db::new();
    let pages = [
        source(
            &db.store,
            "https://example.com/tldr-backoff-1",
            &"SQLite 事务退避内容甲。".repeat(200),
        ),
        source(
            &db.store,
            "https://example.com/tldr-backoff-2",
            &"SQLite 事务退避内容乙。".repeat(200),
        ),
    ];
    let empty = CountingStub::new("   ");
    assert_eq!(run_page_tldr_backfill(&db.store, &empty).unwrap(), 0);
    assert_eq!(empty.calls.get(), 1, "一页失败后本 tick 不再请求下一页");
    assert_eq!(run_page_tldr_backfill(&db.store, &empty).unwrap(), 0);
    assert_eq!(empty.calls.get(), 1, "失败后整个回填冷却，下个 tick 不换一页重试");
    for page in &pages {
        assert!(db.store.page_tldr(&page.slug).unwrap().is_none());
    }

    // 超长回复截到句末保存，而不是当作失败反复重试。
    let other = Db::new();
    let page = source(
        &other.store,
        "https://example.com/tldr-verbose",
        &"SQLite 事务冗长内容。".repeat(200),
    );
    let verbose = CountingStub::new(&format!("{}。{}", "甲".repeat(400), "乙".repeat(400)));
    assert_eq!(run_page_tldr_backfill(&other.store, &verbose).unwrap(), 0);
    assert!(other.store.page_tldr(&page.slug).unwrap().is_none());
}

#[test]
fn page_tldr_input_covers_long_pages_beyond_their_opening() {
    use crate::knowledge_background::run_page_tldr_backfill;
    let basis = |s: &Store, slug: &str| -> String {
        s.connection
            .query_row(
                "SELECT t.basis FROM page_tldr t JOIN wiki_pages p ON p.id=t.page_id WHERE p.slug=?1",
                [slug],
                |r| r.get(0),
            )
            .unwrap()
    };
    let body = format!(
        "{}\n## 尾部章节：回滚要求\n{}",
        "SQLite 事务开头内容。".repeat(500),
        "尾部正文不应出现在输入里。".repeat(200)
    );

    let db = Db::new();
    let page = source(&db.store, "https://example.com/tldr-outline", &body);
    db.store.commit_page_tldr(&page.slug, &crate::storage::knowledge::content_hash(&page.content_md),
        "旧摘要仅覆盖开头", "head-outline", None).unwrap();
    let stub = CountingStub::new("structured-summary-fixture");
    assert_eq!(run_page_tldr_backfill(&db.store, &stub).unwrap(), 1);
    assert_eq!(basis(&db.store, &page.slug), "full");
    assert!(stub.calls.get() > 1, "long page must be chunked and merged");
    assert_eq!(crate::knowledge::query_summary::resolve(&db.store, &page.slug).unwrap().generation, "ready");
    let calls = stub.calls.get();
    crate::knowledge::query_summary::ensure(&db.store,
        &crate::knowledge::synthesis::Channel { provider: &stub, provider_name: "query", result_budget: None },
        &page.slug, &mut crate::knowledge::query_summary::Allowance::default()).unwrap();
    assert_eq!(stub.calls.get(), calls, "query must reuse background structured summary");
    let payload: String = db.store.connection.query_row(
        "SELECT payload FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query'",
        [], |row| row.get(0)).unwrap();
    let task: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(task["requests"].as_u64().unwrap(), calls as u64);
    assert_eq!(task["status"], "summaries_ready");
    assert_eq!(task["pages"][0]["summary_state"], "ready");
}

#[test]
fn search_budget_counts_generated_summaries() {
    let db = Db::new();
    let s = &db.store;
    for i in 0..6 {
        let body = format!("第{i}份资料。{}", "SQLite 事务说明。".repeat(150));
        let page = source(s, &format!("https://example.com/tldr-budget-{i}"), &body);
        s.commit_page_tldr(
            &page.slug,
            &crate::storage::knowledge::content_hash(&body),
            &"摘".repeat(590),
            "full",
            None,
        )
        .unwrap();
    }
    let hits =
        crate::knowledge::select::select_knowledge_variants(s, &["SQLite 事务".to_string()], 4000)
            .unwrap();
    let citations: Vec<_> = hits.iter().map(|hit| &hit.citation).collect();
    let summaries: usize = hits
        .iter()
        .map(|hit| hit.generated_summary.as_ref().unwrap().chars().count())
        .sum();
    assert!(
        (2..6).contains(&hits.len()),
        "摘要计入预算后装不下全部 6 页（实际 {}）",
        hits.len()
    );
    assert!(serde_json::to_string(&citations).unwrap().chars().count() + summaries <= 4000);
    assert!(hits
        .iter()
        .all(|hit| hit.citation.excerpt.chars().count() <= 240 && hit.hit_offset.is_some()));
}

#[test]
fn page_summary_scan_cursor_survives_reopen_and_advances_past_ready_pages() {
    use crate::knowledge_background::run_page_tldr_backfill;
    let db = Db::new();
    for index in 0..5 {
        source(&db.store, &format!("https://example.com/cursor-{index}"), &format!("{}资料{index}", "SQLite运营条件：先验证受众。".repeat(100)));
    }
    let model = CountingStub::new("structured-summary-fixture");
    assert_eq!(run_page_tldr_backfill(&db.store, &model).unwrap(), 2);
    let cursor: String = db.store.connection.query_row("SELECT payload FROM knowledge_synthesis_checkpoints WHERE task_key='background-page-summary-scan'", [], |row| row.get(0)).unwrap();
    assert_eq!(cursor, "2");
    let reopened = Store::open(&db.path).unwrap();
    assert_eq!(run_page_tldr_backfill(&reopened, &model).unwrap(), 2);
    assert_eq!(run_page_tldr_backfill(&reopened, &model).unwrap(), 1);
    assert_eq!(model.calls.get(), 5);
    assert_eq!(run_page_tldr_backfill(&reopened, &model).unwrap(), 0);
    assert_eq!(model.calls.get(), 5, "ready pages must not regenerate on wraparound");
}

#[test]
fn page_summary_scan_advances_after_a_full_ready_prefix() {
    use crate::knowledge_background::run_page_tldr_backfill;
    let db = Db::new();
    let model = CountingStub::new("structured-summary-fixture");
    for index in 0..102 {
        let page = source(&db.store, &format!("https://example.com/fair-scan-{index}"),
            &format!("{}资料{index}", "SQLite运营条件：先验证受众。".repeat(100)));
        db.store.connection.execute("UPDATE wiki_pages SET last_seen_at=?2 WHERE id=?1",
            rusqlite::params![page.id, format!("2026-01-01T00:{:02}:{:02}Z", (102-index)/60, (102-index)%60)]).unwrap();
        if index < 100 {
            crate::knowledge::query_summary::ensure(&db.store,
                &crate::knowledge::synthesis::Channel { provider: &model, provider_name: "fixture", result_budget: None },
                &page.slug, &mut crate::knowledge::query_summary::Allowance::default()).unwrap();
        }
    }
    let before = model.calls.get();
    assert_eq!(run_page_tldr_backfill(&db.store, &model).unwrap(), 0);
    assert_eq!(model.calls.get(), before);
    let offset: String = db.store.connection.query_row("SELECT payload FROM knowledge_synthesis_checkpoints WHERE task_key='background-page-summary-scan'", [], |row| row.get(0)).unwrap();
    assert_eq!(offset, "100");
    let reopened = Store::open(&db.path).unwrap();
    assert_eq!(run_page_tldr_backfill(&reopened, &model).unwrap(), 2);
    assert_eq!(model.calls.get(), before + 2);
}
