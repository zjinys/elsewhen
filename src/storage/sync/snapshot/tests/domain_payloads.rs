use super::export;
use super::pair;
use super::stage;
use super::*;

#[test]
fn narrative_snapshot_keeps_manual_text_and_forgetting() {
    let source = Database::new();
    let target = Database::new();
    source.enable("a");
    target.enable("b");
    pair(&source, &target);
    let document = source
        .store
        .edit_narrative("empty", "保留的人工内容\n\n要忘记的内容")
        .unwrap();
    source
        .store
        .forget_narrative(&document.revision, &document.paragraphs[1].id)
        .unwrap();
    let key = ContentKey::generate().unwrap();
    let signer = DeviceIdentity::generate().unwrap();
    let id = Uuid::new_v4().to_string();
    let (chunks, manifest) = export(&source.store, "b", &id, &key, &signer);
    target.store.begin_snapshot_import(&id, "a", 1).unwrap();
    stage(&target.store, &id, "a", &chunks, &key, &signer.public_key());
    assert!(
        target
            .store
            .publish_snapshot(&id, "a", 1, &manifest, &key, &signer.public_key())
            .unwrap()
    );
    assert_eq!(
        target.store.narrative_document().unwrap(),
        source.store.narrative_document().unwrap()
    );
}

#[test]
fn snapshot_carries_wiki_todos_goals_rules_and_continues_incremental() {
    let a = Database::new();
    let b = Database::new();
    a.enable("a");
    b.enable("b");
    pair(&a, &b);
    // ---- 源端：五类对象 + 全部同步轨迹 ----
    let conversation = a.store.create_conversation(Some("工作"), None).unwrap();
    a.store
        .submit_conversation_input(&conversation, "上下文消息", None)
        .unwrap();
    // wiki 页：直接落行 + 事务内捕获（真实事件 id 证据）。
    a.store
        .connection
        .execute(
            "INSERT INTO wiki_pages(id,slug,kind,title,summary,content_md,tags,source_event_ids,evidence_count,first_seen_at,last_seen_at,status,created_at,updated_at,area) VALUES('wpage-1','topic/snap','topic','快照页','','v1 正文','[]','[]',1,'t1','t1','active','t1','t1','insight')",
            [],
        )
        .unwrap();
    {
        let tx = a.store.begin_write_transaction().unwrap();
        a.store.sync_record_wiki_page("wpage-1", false).unwrap();
        if let Some(tx) = tx {
            tx.commit().unwrap();
        }
    }
    a.store
        .save_wiki_page_content("topic/snap", "v2 正文", "[human] 修订", None)
        .unwrap();
    let todo = a
        .store
        .create_todo("快照待办", "high", None, None, None, None, false)
        .unwrap()
        .id;
    a.store
        .update_todo(&todo, "快照待办·改", None, Some("high"), None)
        .unwrap();
    a.store
        .create_goal("快照目标一", crate::storage::GoalPhase::Near)
        .unwrap();
    a.store
        .create_goal("快照目标二", crate::storage::GoalPhase::Mid)
        .unwrap();
    let rule = a
        .store
        .add_rule("快照规则", crate::storage::RuleStatus::Active, None)
        .unwrap();

    a.store
        .set_rule_trigger(&rule, Some("conversation"), Some(&["保存".into()]), true)
        .unwrap();
    // ---- 快照导出 → 新 staging 导入 ----
    let key = ContentKey::generate().unwrap();
    let signer = DeviceIdentity::generate().unwrap();
    let id = Uuid::new_v4().to_string();
    let (chunks, manifest) = export(&a.store, "b", &id, &key, &signer);
    b.store.begin_snapshot_import(&id, "a", 1).unwrap();
    stage(&b.store, &id, "a", &chunks, &key, &signer.public_key());
    assert!(
        b.store
            .publish_snapshot(&id, "a", 1, &manifest, &key, &signer.public_key())
            .unwrap()
    );
    // 五类对象全部落地。
    assert_eq!(b.count("wiki_pages"), 1);
    assert_eq!(b.count("todos"), 1);
    assert_eq!(b.count("goals"), 2);
    assert_eq!(b.count("rules"), 1);
    let restored = b.store.list_active_rules().unwrap().pop().unwrap();
    assert!(restored.always_check);
    assert_eq!(restored.trigger_keywords.as_deref(), Some(r#"["保存"]"#));
    let title: String = b
        .store
        .connection
        .query_row("SELECT title FROM todos WHERE id=?1", [&todo], |r| r.get(0))
        .unwrap();
    assert_eq!(title, "快照待办·改", "按 head 采纳的最新行落地");
    let content: String = b
        .store
        .connection
        .query_row(
            "SELECT content_md FROM wiki_pages WHERE id='wpage-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(content, "v2 正文");
    // head/足迹种类的完备性。
    let kinds: Vec<(String, i64)> = {
        let mut stmt = b
            .store
            .connection
            .prepare("SELECT object_kind,count(*) FROM sync_object_heads GROUP BY object_kind ORDER BY object_kind")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    assert_eq!(
        kinds,
        vec![
            ("conversation".into(), 1),
            ("goal".into(), 2),
            ("rule".into(), 1),
            ("todo".into(), 1),
            ("wiki_page".into(), 1),
        ],
        "五类对象的 head 全量重建"
    );
    let slug_seen: i64 = b
        .store
        .connection
        .query_row(
            "SELECT count(*) FROM sync_wiki_slug_seen WHERE slug='topic/snap'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(slug_seen, 1, "足迹随页面行重建，会话引用锚不悬空");
    assert!(b.count("wiki_revisions") >= 1, "页面修订随行携带");
    assert!(b.count("sync_known_revisions") >= 6);

    // ---- 恢复后增量继续：A 再改待办，B 正常收到且无冲突 ----
    let reopened_store = Store::open(&b.store.path).unwrap();
    a.store
        .update_todo(&todo, "快照后增量修改", None, Some("high"), None)
        .unwrap();
    for operation in a.store.pending_sync_operations("b", 100).unwrap() {
        reopened_store
            .receive_sync_operation("a", &serde_json::to_vec(&operation).unwrap())
            .unwrap();
    }
    let incremental: String = reopened_store
        .connection
        .query_row("SELECT title FROM todos WHERE id=?1", [&todo], |r| r.get(0))
        .unwrap();
    assert_eq!(incremental, "快照后增量修改");
    assert_eq!(reopened_store.list_object_conflicts().unwrap().len(), 0);
}

#[test]
fn snapshot_carries_knowledge_reviews_and_reading_states() {
    let a = Database::new();
    let b = Database::new();
    a.enable("a");
    b.enable("b");
    pair(&a, &b);
    // ---- 源端：一个知识页 + 评审行 + 阅读状态 ----
    a.store
        .connection
        .execute(
            "INSERT INTO wiki_pages(id,slug,kind,title,summary,content_md,tags,source_event_ids,evidence_count,first_seen_at,last_seen_at,status,created_at,updated_at,area) VALUES('wpage-k','topic/snap','topic','快照知识页','','正文','[]','[]',1,'t1','t1','active','t1','t1','insight')",
            [],
        )
        .unwrap();
    {
        let tx = a.store.begin_write_transaction().unwrap();
        a.store.sync_record_wiki_page("wpage-k", false).unwrap();
        a.store
            .connection
            .execute(
                "INSERT INTO knowledge_maintenance_reviews(fingerprint,page_id,resolution,created_at,issue_description) VALUES('fp-snap','wpage-k','dismissed','2026-01-01T00:00:00Z','上游已变更')",
                [],
            )
            .unwrap();
        a.store.sync_record_knowledge_review("fp-snap").unwrap();
        a.store
            .connection
            .execute(
                "INSERT INTO knowledge_reading_states(page_id,state,updated_at) VALUES('wpage-k','valuable','2026-01-02T00:00:00Z')",
                [],
            )
            .unwrap();
        a.store.sync_record_reading_state("wpage-k").unwrap();
        if let Some(tx) = tx {
            tx.commit().unwrap();
        }
    }
    // ---- 快照导出 → 空库导入 ----
    let key = ContentKey::generate().unwrap();
    let signer = DeviceIdentity::generate().unwrap();
    let id = Uuid::new_v4().to_string();
    let (chunks, manifest) = export(&a.store, "b", &id, &key, &signer);
    b.store.begin_snapshot_import(&id, "a", 1).unwrap();
    stage(&b.store, &id, "a", &chunks, &key, &signer.public_key());
    assert!(
        b.store
            .publish_snapshot(&id, "a", 1, &manifest, &key, &signer.public_key())
            .unwrap()
    );
    assert_eq!(b.count("wiki_pages"), 1);
    assert_eq!(b.count("knowledge_maintenance_reviews"), 1);
    assert_eq!(b.count("knowledge_reading_states"), 1);
    let review: (String, String) = b
        .store
        .connection
        .query_row(
            "SELECT page_id,resolution FROM knowledge_maintenance_reviews WHERE fingerprint='fp-snap'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(review, ("wpage-k".into(), "dismissed".into()));
    let reading: (String, String) = b
        .store
        .connection
        .query_row(
            "SELECT state,updated_at FROM knowledge_reading_states WHERE page_id='wpage-k'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(reading, ("valuable".into(), "2026-01-02T00:00:00Z".into()));

    // ---- 快照 bootstrap 后增量继续：A 端新评审 B 正常收到 ----
    let reopened = Store::open(&b.store.path).unwrap();
    {
        let tx = a.store.begin_write_transaction().unwrap();
        a.store
            .connection
            .execute(
                "INSERT INTO knowledge_maintenance_reviews(fingerprint,page_id,resolution,created_at,issue_description) VALUES('fp-snap-2','wpage-k','acknowledged','2026-01-03T00:00:00Z',NULL)",
                [],
            )
            .unwrap();
        a.store.sync_record_knowledge_review("fp-snap-2").unwrap();
        if let Some(tx) = tx {
            tx.commit().unwrap();
        }
    }
    for operation in a.store.pending_sync_operations("b", 100).unwrap() {
        reopened
            .receive_sync_operation("a", &serde_json::to_vec(&operation).unwrap())
            .unwrap();
    }
    let incremental: i64 = reopened
        .connection
        .query_row(
            "SELECT count(*) FROM knowledge_maintenance_reviews",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(incremental, 2, "评审行随流到达，无冲突立案");
}

#[test]
fn snapshot_carries_wiki_assets_and_recipient_self_heals_image_bytes() {
    let a = Database::new();
    let b = Database::new();
    a.enable("a");
    b.enable("b");
    pair(&a, &b);
    // ---- 源端：导入完成形态——正文占位符 + 本机文件 ----
    let rel = "tweet_images/2099471972589576451/img_1.jpg";
    let bytes: Vec<u8> = (0..64u32).map(|i| (i % 251) as u8).collect();
    let data_dir = a.store.path.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(data_dir.join("tweet_images/2099471972589576451")).unwrap();
    std::fs::write(data_dir.join(rel), &bytes).unwrap();
    let draft = crate::storage::WikiPageDraft {
        slug: "tweet-2099471972589576451".into(),
        kind: "source".into(),
        title: "带图推文".into(),
        summary: "…".into(),
        content_md: format!("正文。\n\n![]({{{{tweet-image:{rel}}}}})\n"),
        tags: vec!["tweet".into()],
        source_event_ids: vec![],
        status: "active".into(),
        reason: "URL 导入".into(),
        source_url: Some("https://x.com/u/status/2099471972589576451".into()),
    };
    a.store
        .upsert_wiki_page(&draft, crate::storage::ContentPolicy::Always)
        .unwrap();
    // 保存即收资产（字节入 DB，占位符原样入库）。
    assert_eq!(a.count("wiki_assets"), 1, "保存路径收集图片字节");
    let stored: String = a
        .store
        .connection
        .query_row(
            "SELECT content_md FROM wiki_pages WHERE slug='tweet-2099471972589576451'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        stored.contains("{{tweet-image:"),
        "入库是占位符而非本机路径"
    );
    assert!(
        !stored.contains(&data_dir.display().to_string()),
        "本机绝对路径不得入库"
    );

    // ---- 快照导出 → 新 staging 导入 ----
    let key = ContentKey::generate().unwrap();
    let signer = DeviceIdentity::generate().unwrap();
    let id = Uuid::new_v4().to_string();
    let (chunks, manifest) = export(&a.store, "b", &id, &key, &signer);
    b.store.begin_snapshot_import(&id, "a", 1).unwrap();
    stage(&b.store, &id, "a", &chunks, &key, &signer.public_key());
    assert!(
        b.store
            .publish_snapshot(&id, "a", 1, &manifest, &key, &signer.public_key())
            .unwrap()
    );

    assert_eq!(b.count("wiki_assets"), 1, "台账随快照 v3 落地");
    let (sha_db, size_db): (String, i64) = b
        .store
        .connection
        .query_row(
            "SELECT sha256,size FROM wiki_assets WHERE rel=?1",
            [rel],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(size_db, bytes.len() as i64);
    assert_eq!(sha_db.len(), 64);

    // ---- 接收端：文件段直达磁盘（不再经 DB 自愈）----
    let b_dir = b.store.path.parent().unwrap();
    let expected_path = b_dir.join(rel);
    assert!(
        expected_path.exists(),
        "快照 apply 直接把文件写到接收端数据目录"
    );
    assert_eq!(
        std::fs::read(&expected_path).unwrap(),
        bytes,
        "落盘字节与源一致"
    );
    let resolved = crate::storage::wiki_images::resolve_wiki_image_refs(&b.store, &stored);
    assert!(
        resolved.contains(&expected_path.display().to_string()),
        "解析指向接收端自己的数据目录：{resolved}"
    );

    // ---- apply 层负向：rel / mime / hash 三道闸门各拒一次 ----
    let empty_manifest = || super::SnapshotManifest {
        version: super::SNAPSHOT_VERSION,
        id: id.clone(),
        dataset_id: "dataset".into(),
        source_device_id: "a".into(),
        recipient_device_id: "b".into(),
        processor_device_id: "a".into(),
        key_version: 1,
        chunks: 0,
        bytes: 0,
        records: 0,
        digest: String::new(),
        frontiers: Default::default(),
        logical_clock: 0,
        transport: None,
        blob_id: None,
    };
    let real_sha = {
        use ring::digest::{Digest, SHA256};
        let d: Digest = ring::digest::digest(&SHA256, &bytes);
        d.as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    let bytes_hex = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let file_record = |rel: &str, mime: &str, sha: &str, hex: &str| super::Record::WikiFile {
        rel: rel.into(),
        sha256: sha.into(),
        mime: mime.into(),
        size: bytes.len() as i64,
        bytes_hex: hex.into(),
    };
    let ledger_row = |rel: &str, mime: &str, sha: &str| super::Record::WikiAsset {
        rel: rel.into(),
        sha256: sha.into(),
        mime: mime.into(),
        size: bytes.len() as i64,
    };
    let mut seen = false;
    // 正向：合法记录可 apply（直接对 b 再来一次，幂等 OR REPLACE）。
    b.store
        .apply_snapshot_record(
            &id,
            &empty_manifest(),
            &file_record(rel, "image/jpeg", &real_sha, &bytes_hex),
            &mut seen,
        )
        .unwrap();
    // rel 形态不合法。
    let err = b
        .store
        .apply_snapshot_record(
            &id,
            &empty_manifest(),
            &file_record(
                "tweet_images/../etc/img_1.jpg",
                "image/jpeg",
                &real_sha,
                &bytes_hex,
            ),
            &mut seen,
        )
        .unwrap_err();
    assert!(
        err.to_string().contains("sync_snapshot_wiki_file_invalid"),
        "{err}"
    );
    // mime 不在白名单。
    let err = b
        .store
        .apply_snapshot_record(
            &id,
            &empty_manifest(),
            &file_record(rel, "image/svg+xml", &real_sha, &bytes_hex),
            &mut seen,
        )
        .unwrap_err();
    assert!(
        err.to_string().contains("sync_snapshot_wiki_file_invalid"),
        "{err}"
    );
    // 字节与 sha256 不一致（传输位翻转逃过加密也会在此被拦）。
    let mut tampered = bytes_hex.clone();
    let last = tampered.len() - 2;
    tampered.replace_range(last.., &format!("{:02x}", bytes[bytes.len() - 1] ^ 0xff));
    let err = b
        .store
        .apply_snapshot_record(
            &id,
            &empty_manifest(),
            &file_record(rel, "image/jpeg", &real_sha, &tampered),
            &mut seen,
        )
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("sync_snapshot_wiki_file_hash_mismatch"),
        "{err}"
    );
    // 台账行：mime 白名单同样生效（hash 一致性由 WikiFile 闸门验）。
    let err = b
        .store
        .apply_snapshot_record(
            &id,
            &empty_manifest(),
            &ledger_row(rel, "image/svg+xml", &real_sha),
            &mut seen,
        )
        .unwrap_err();
    assert!(
        err.to_string().contains("sync_snapshot_wiki_asset_invalid"),
        "{err}"
    );
}

#[test]
fn snapshot_applies_legacy_absolute_path_wiki_rows_as_placeholders() {
    let a = Database::new();
    let b = Database::new();
    a.enable("a");
    b.enable("b");
    pair(&a, &b);
    // 旧 v2 代的行形态：正文里是发送端本机绝对路径（未折叠存量）。
    a.store
        .connection
        .execute(
            "INSERT INTO wiki_pages(id,slug,kind,title,summary,content_md,tags,source_event_ids,evidence_count,first_seen_at,last_seen_at,status,created_at,updated_at,area) \
             VALUES('wp-old','tweet-42','source','旧端页','',?1,'[]','[]',1,'t1','t1','active','t1','t1','imported')",
            ["看这张 ![](/home/old-user/.local/share/elsewhen/tweet_images/42/img_1.jpg)"],
        )
        .unwrap();
    {
        let tx = a.store.begin_write_transaction().unwrap();
        a.store.sync_record_wiki_page("wp-old", false).unwrap();
        if let Some(tx) = tx {
            tx.commit().unwrap();
        }
    }
    let key = ContentKey::generate().unwrap();
    let signer = DeviceIdentity::generate().unwrap();
    let id = Uuid::new_v4().to_string();
    let (chunks, manifest) = export(&a.store, "b", &id, &key, &signer);
    b.store.begin_snapshot_import(&id, "a", 1).unwrap();
    stage(&b.store, &id, "a", &chunks, &key, &signer.public_key());
    assert!(
        b.store
            .publish_snapshot(&id, "a", 1, &manifest, &key, &signer.public_key())
            .unwrap()
    );
    let content: String = b
        .store
        .connection
        .query_row(
            "SELECT content_md FROM wiki_pages WHERE id='wp-old'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        content.contains("![]({{tweet-image:tweet_images/42/img_1.jpg}})")
            && !content.contains("/home/old-user"),
        "接收端落地必须已是占位符：{content}"
    );
}

#[test]
fn snapshot_carries_negative_knowledge_to_new_devices() {
    // 摘录孵化闭环（migration 50）：负知识（identity + 否定原因）必须跨
    // 设备——「你否定过这条来源」的提示在新设备上仍然成立。
    let a = Database::new();
    let b = Database::new();
    a.enable("a");
    b.enable("b");
    pair(&a, &b);
    let page = a
        .store
        .upsert_wiki_page(
            &crate::storage::WikiPageDraft {
                slug: "source-neg".into(),
                kind: "source".into(),
                title: "跑步治愈关节炎".into(),
                summary: "跑步治愈关节炎".into(),
                content_md: "跑步治愈关节炎".into(),
                tags: vec![],
                source_event_ids: vec![],
                status: "active".into(),
                reason: "test import".into(),
                source_url: Some("https://example.com/neg".into()),
            },
            crate::storage::ContentPolicy::Always,
        )
        .unwrap()
        .page;
    a.store
        .set_wiki_opinion(&page.slug, Some("reject"))
        .unwrap();
    a.store
        .connection
        .execute(
            "UPDATE knowledge_sources SET reject_reason='伪科学，已辟谣' WHERE id IN
             (SELECT source_id FROM knowledge_source_pages WHERE page_id=?1)",
            [&page.id],
        )
        .unwrap();

    let key = ContentKey::generate().unwrap();
    let signer = DeviceIdentity::generate().unwrap();
    let id = Uuid::new_v4().to_string();
    let (chunks, manifest) = export(&a.store, "b", &id, &key, &signer);
    b.store.begin_snapshot_import(&id, "a", 1).unwrap();
    stage(&b.store, &id, "a", &chunks, &key, &signer.public_key());
    assert!(
        b.store
            .publish_snapshot(&id, "a", 1, &manifest, &key, &signer.public_key())
            .unwrap()
    );
    let rows: Vec<(String, Option<String>, Option<String>)> = b
        .store
        .connection
        .prepare(
            "SELECT identity,opinion,reject_reason FROM knowledge_sources WHERE opinion='reject'",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert!(
        rows.iter()
            .any(|(_, _, reason)| reason.as_deref() == Some("伪科学，已辟谣")),
        "负知识原因必须随快照到达新设备；实际 {rows:?}"
    );
    // wiki_pages 行也断层台判定源：同步后的 B 端能指导台账提示
    let hit = b
        .store
        .rejection_for_source(Some("https://example.com/neg"), "跑步治愈关节炎")
        .unwrap();
    assert_eq!(hit.as_deref(), Some("伪科学，已辟谣"));
}

#[test]
fn snapshot_carries_plans_with_steps_and_incremental_metadata() {
    // P1（AI 为中心的意图拆解）：计划整行携带 + goals.plan_id/step_index
    // 随行落地；快照后 PlanChanged 增量走同一 CAS 框架，无冲突立案。
    let a = Database::new();
    let b = Database::new();
    a.enable("a");
    b.enable("b");
    pair(&a, &b);
    // ---- 源端：一条计划 + 两个步骤（一活跃一等待）----
    let plan = a
        .store
        .create_plan(
            "3 年内月入 10 万",
            "可持续的独立收入",
            r#"[{"kind":"现状假设","text":"主业占用 60% 时间"}]"#,
        )
        .unwrap();
    let step1 = a
        .store
        .create_goal("第一步：验证付费意愿", crate::storage::GoalPhase::Near)
        .unwrap();
    let step2 = a
        .store
        .create_goal(
            "第二步：做出可售卖的最小方案",
            crate::storage::GoalPhase::Mid,
        )
        .unwrap();
    a.store
        .attach_goal_to_plan(&step1.id, &plan.id, Some(1))
        .unwrap();
    a.store
        .attach_goal_to_plan(&step2.id, &plan.id, Some(2))
        .unwrap();
    a.store.pause_goal(&step2.id).unwrap();

    // ---- 快照导出 → 空 staging 导入 ----
    let key = ContentKey::generate().unwrap();
    let signer = DeviceIdentity::generate().unwrap();
    let id = Uuid::new_v4().to_string();
    let (chunks, manifest) = export(&a.store, "b", &id, &key, &signer);
    b.store.begin_snapshot_import(&id, "a", 1).unwrap();
    stage(&b.store, &id, "a", &chunks, &key, &signer.public_key());
    assert!(
        b.store
            .publish_snapshot(&id, "a", 1, &manifest, &key, &signer.public_key())
            .unwrap()
    );
    assert_eq!(b.count("goal_plans"), 1, "计划整行随快照携带");
    assert_eq!(b.count("goals"), 2);
    let (intent, plan_status): (String, String) = b
        .store
        .connection
        .query_row(
            "SELECT intent_text,status FROM goal_plans WHERE id=?1",
            [&plan.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(intent, "3 年内月入 10 万");
    assert_eq!(plan_status, "active");
    let (pid, idx, goal_status): (Option<String>, Option<i64>, String) = b
        .store
        .connection
        .query_row(
            "SELECT plan_id,step_index,status FROM goals WHERE id=?1",
            [&step2.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(pid.as_deref(), Some(plan.id.as_str()));
    assert_eq!(idx, Some(2));
    assert_eq!(goal_status, "paused", "等待步骤按落库状态携带");
    let plan_heads: i64 = b
        .store
        .connection
        .query_row(
            "SELECT count(*) FROM sync_object_heads WHERE object_kind='plan'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(plan_heads, 1, "plan 种类 head 随快照重建");

    // ---- 快照后增量：A 改计划元数据 → B 收下 PlanChanged，无冲突 ----
    let reopened = Store::open(&b.store.path).unwrap();
    a.store
        .update_plan_meta(&plan.id, "改后的愿景", "[]")
        .unwrap();
    for operation in a.store.pending_sync_operations("b", 100).unwrap() {
        reopened
            .receive_sync_operation("a", &serde_json::to_vec(&operation).unwrap())
            .unwrap();
    }
    let vision: String = reopened
        .connection
        .query_row(
            "SELECT vision FROM goal_plans WHERE id=?1",
            [&plan.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(vision, "改后的愿景");
    assert_eq!(reopened.list_object_conflicts().unwrap().len(), 0);
}

#[test]
fn knowledge_language_snapshot_carries_policy_but_not_local_prompts_or_capability_evidence() {
    let a = Database::new();
    let b = Database::new();
    // A standalone policy is established before this legacy fixture enables
    // sync. Real signed-roster verification has separate signed-owner tests.
    let policy = a.store.set_knowledge_language("en", 0).unwrap();
    a.store.register_prompts().unwrap();
    let revision = a
        .store
        .save_prompt_revision("chat.personal.policy", "en", "LOCAL-ONLY-PROMPT", None, "")
        .unwrap();
    a.store
        .activate_prompt("chat.personal.policy", "en", Some(&revision), 0)
        .unwrap();
    a.enable("a");
    b.enable("b");
    pair(&a, &b);
    let key = ContentKey::generate().unwrap();
    let signer = DeviceIdentity::generate().unwrap();
    let id = Uuid::new_v4().to_string();
    let (chunks, manifest) = export(&a.store, "b", &id, &key, &signer);
    b.store.begin_snapshot_import(&id, "a", 1).unwrap();
    stage(&b.store, &id, "a", &chunks, &key, &signer.public_key());
    assert!(
        b.store
            .publish_snapshot(&id, "a", 1, &manifest, &key, &signer.public_key())
            .unwrap()
    );
    assert_eq!(b.store.knowledge_language_policy().unwrap(), policy);
    assert_eq!(b.count("sync_language_capabilities"), 0);
    assert_eq!(b.count("prompt_activations"), 0);
    assert_eq!(b.count("prompt_bundles"), 0);
    assert_eq!(b.store.prompt_language_preferences().unwrap().generation, 0);
}

#[test]
fn scout_research_and_frozen_evidence_survive_snapshot_import() {
    let a = Database::new();
    let b = Database::new();
    a.enable("a");
    b.enable("b");
    pair(&a, &b);
    let saved=a.store.save_scout_research(serde_json::json!({"instance_id":"fixture","product_id":"p","title":"P","state":"watching","question":"Who pays?","evidence":{"payload":{"price_cents":2900},"as_of":"2026-11-17"}}),None).unwrap();
    a.store
        .save_scout_preferences(serde_json::json!({"audience":"Designers"}), None)
        .unwrap();
    let key = ContentKey::generate().unwrap();
    let signer = DeviceIdentity::generate().unwrap();
    let id = Uuid::new_v4().to_string();
    let (chunks, manifest) = export(&a.store, "b", &id, &key, &signer);
    b.store.begin_snapshot_import(&id, "a", 1).unwrap();
    stage(&b.store, &id, "a", &chunks, &key, &signer.public_key());
    assert!(
        b.store
            .publish_snapshot(&id, "a", 1, &manifest, &key, &signer.public_key())
            .unwrap()
    );
    b.store.clear_scout_mirror().unwrap();
    assert_eq!(
        b.store.scout_preferences().unwrap()["audience"],
        "Designers"
    );
    assert_eq!(
        b.store.scout_research_list().unwrap()[0]["evidence"]["payload"]["price_cents"],
        2900
    );
    assert_eq!(
        b.store.scout_research_list().unwrap()[0]["slug"],
        saved["slug"]
    );
}

#[test]
fn work_item_snapshot_keeps_discussion_and_immutable_result_idempotency() {
    let a = Database::new();
    let b = Database::new();
    a.enable("a");
    b.enable("b");
    pair(&a, &b);
    let todo = a
        .store
        .create_todo("Backup", "normal", None, None, None, None, false)
        .unwrap();
    let page = a.store.open_todo_discussion(&todo.id).unwrap();
    let result = a
        .store
        .record_todo_result(&todo.id, "Restore passed", "snapshot-result", None)
        .unwrap();
    let key = ContentKey::generate().unwrap();
    let signer = DeviceIdentity::generate().unwrap();
    let id = Uuid::new_v4().to_string();
    let (chunks, manifest) = export(&a.store, "b", &id, &key, &signer);
    b.store.begin_snapshot_import(&id, "a", 1).unwrap();
    stage(&b.store, &id, "a", &chunks, &key, &signer.public_key());
    assert!(
        b.store
            .publish_snapshot(&id, "a", 1, &manifest, &key, &signer.public_key())
            .unwrap()
    );
    assert_eq!(b.store.open_todo_discussion(&todo.id).unwrap().id, page.id);
    assert_eq!(
        b.store
            .record_todo_result(&todo.id, "Restore passed", "snapshot-result", None)
            .unwrap(),
        result
    );
    assert_eq!(
        b.store.todo_results(&todo.id).unwrap()["results"][0]["context"]["title"],
        "Backup"
    );
}

#[test]
fn snapshot_memory_and_translations_continue_with_incremental_edits() {
    let a = Database::new();
    let b = Database::new();
    a.enable("a");
    b.enable("b");
    pair(&a, &b);
    a.store
        .connection
        .execute(
            "INSERT INTO personal_memory_policy VALUES('compact_index','true')",
            [],
        )
        .unwrap();
    let id = hash(&serde_json::to_vec(&(3, "en", "你好", "[]")).unwrap());
    a.store.connection.execute("INSERT INTO translation_artifacts(id,source_text,target_locale,contract_version,translated_text) VALUES(?1,'你好','en',3,'Hello')",[&id]).unwrap();
    let body = "Snapshot memory";
    let body_hash = crate::storage::knowledge::content_hash(body);
    a.store.connection.execute("INSERT INTO personal_memory_claims(id,page_slug,body_hash,kind,subject,predicate,state,scope,conversation_id,confirmed_hash,basis_json,updated_at,review_after,content) VALUES('snapshot-memory','',?1,'semantic','user','style','active','personal','conv',?1,'[]','t','t',?2)",params![body_hash,body]).unwrap();
    let key = ContentKey::generate().unwrap();
    let signer = DeviceIdentity::generate().unwrap();
    let snap = Uuid::new_v4().to_string();
    let (chunks, manifest) = export(&a.store, "b", &snap, &key, &signer);
    b.store.begin_snapshot_import(&snap, "a", 1).unwrap();
    stage(&b.store, &snap, "a", &chunks, &key, &signer.public_key());
    b.store
        .publish_snapshot(&snap, "a", 1, &manifest, &key, &signer.public_key())
        .unwrap();
    assert_eq!(
        b.store.memory_policy("compact_index").unwrap().as_deref(),
        Some("true")
    );
    assert_eq!(b.count("personal_memory_claims"), 1);
    a.store.connection.execute("UPDATE personal_memory_claims SET pinned=1,version=version+1 WHERE id='snapshot-memory'",[]).unwrap();
    assert_eq!(b.count("translation_artifacts"), 1);
    a.store
        .connection
        .execute(
            "UPDATE personal_memory_policy SET value='false' WHERE key='compact_index'",
            [],
        )
        .unwrap();
    for op in a.store.pending_sync_operations("b", 100).unwrap() {
        b.store
            .receive_sync_operation("a", &serde_json::to_vec(&op).unwrap())
            .unwrap();
    }
    assert!(
        b.store
            .memory_claim("snapshot-memory")
            .unwrap()
            .unwrap()
            .pinned
    );
    assert_eq!(
        b.store.memory_policy("compact_index").unwrap().as_deref(),
        Some("false")
    );
}

#[test]
fn recovered_translation_fills_incomplete_cache_and_preserves_complete_result() {
    let source = Database::new();
    let target = Database::new();
    for db in [&source, &target] {
        db.store.connection.execute("INSERT INTO translation_artifacts(id,source_text,target_locale,contract_version,translated_text) VALUES('completed','source','en',3,'saved')", []).unwrap();
    }
    source.store.connection.execute("INSERT INTO translation_artifacts(id,source_text,target_locale,contract_version,translated_text) VALUES('running','source','en',3,'remote')", []).unwrap();
    target.store.connection.execute("INSERT INTO translation_artifacts(id,source_text,target_locale,contract_version,lease_owner,lease_until) VALUES('running','source','en',3,'local',9999999999)", []).unwrap();
    source
        .store
        .connection
        .execute(
            "UPDATE translation_artifacts SET translated_text='other' WHERE id='completed'",
            [],
        )
        .unwrap();
    super::super::recovery::copy_rows(
        &source.store.connection,
        &target.store.connection,
        "translation_artifacts",
        true,
    )
    .unwrap();
    let row:(String,Option<String>,Option<i64>) = target.store.connection.query_row("SELECT translated_text,lease_owner,lease_until FROM translation_artifacts WHERE id='running'",[],|r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(row, ("remote".into(), None, None));
    let saved: String = target
        .store
        .connection
        .query_row(
            "SELECT translated_text FROM translation_artifacts WHERE id='completed'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(saved, "saved");
}
