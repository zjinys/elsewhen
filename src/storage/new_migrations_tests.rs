//! new_migrations 内嵌测试平移。

use super::*;

fn memory_db() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    initialize(&mut connection).unwrap();
    connection
}

#[test]
fn v93_preserves_existing_memory_content_decisions_and_usage() {
    let mut connection = Connection::open_in_memory().unwrap();
    initialize_test_version(&mut connection, 92).unwrap();
    connection.execute("INSERT INTO personal_memory_claims(id,page_slug,body_hash,kind,subject,predicate,state,scope,conversation_id,version,confirmed_hash,basis_json,updated_at,review_after) VALUES('claim','saved','hash','procedural','user','preference','active','personal','owner',7,'hash','[]','t','t')",[]).unwrap();
    connection.execute("INSERT INTO personal_memory_decisions(id,claim_id,conversation_id,operation,expected_version,args_json,created_at) VALUES('decision','claim','owner','confirm',6,'{}','t')",[]).unwrap();
    connection.execute("INSERT INTO personal_memory_receipts(attempt_id,request_id,claim_id,claim_version,access_kind,outcome,created_at) VALUES('attempt','request','claim',7,'cited','sent','t')",[]).unwrap();
    initialize(&mut connection).unwrap();
    initialize(&mut connection).unwrap();
    let values: (i64,String,bool,bool,String) = connection.query_row("SELECT version,confirmed_hash,pinned,excluded,salience FROM personal_memory_claims WHERE id='claim'",[],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?))).unwrap();
    assert_eq!(values, (7, "hash".into(), false, false, "normal".into()));
    for table in ["personal_memory_decisions", "personal_memory_receipts"] {
        assert_eq!(
            connection
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }
    assert_eq!(
        connection
            .query_row(
                "SELECT COUNT(*) FROM personal_memory_goal_links",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
}

#[test]
fn v90_preserves_domain_rows_and_only_restarts_uncached_partial_exports() {
    let mut connection = Connection::open_in_memory().unwrap();
    initialize_test_version(&mut connection, 89).unwrap();
    connection.execute("INSERT INTO events(id,occurred_at,recorded_at,raw_text,source,created_at,updated_at) VALUES('saved','t','t','immutable original','test','t','t')",[]).unwrap();
    for (id, state, index) in [
        ("partial", "building", 32),
        ("new", "building", 0),
        ("complete", "ready", 45),
        ("ack", "acknowledged", 45),
    ] {
        connection.execute("INSERT INTO sync_snapshot_exports(id,recipient_device_id,key_version,state,transport,blob_index) VALUES(?1,'peer',1,?2,'blob',?3)", rusqlite::params![id,state,index]).unwrap();
    }
    connection.execute("INSERT INTO sync_operations(op_id,origin_device_id,origin_stream_id,origin_sequence,payload,payload_hash,local,state) VALUES('stream:1','peer','stream',1,'{}','hash',0,'applied')",[]).unwrap();
    initialize(&mut connection).unwrap();
    let states: Vec<(String, String)> = connection
        .prepare("SELECT id,state FROM sync_snapshot_exports ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        states,
        vec![
            ("ack".into(), "acknowledged".into()),
            ("complete".into(), "ready".into()),
            ("new".into(), "building".into()),
            ("partial".into(), "aborted".into())
        ]
    );
    let original: String = connection
        .query_row("SELECT raw_text FROM events WHERE id='saved'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(original, "immutable original");
    let sender: String = connection
        .query_row(
            "SELECT received_from_device_id FROM sync_operations WHERE op_id='stream:1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(sender, "peer");
}

fn insert(connection: &Connection, id: &str, phase: &str, status: &str) {
    connection
        .execute(
            "INSERT INTO goals(id, content, phase, status, created_at, updated_at, superseded_at)
             VALUES (?1, 'x', ?2, ?3, 't', 't', ?4)",
            rusqlite::params![
                id,
                phase,
                status,
                if status == "active" { None } else { Some("t0") }
            ],
        )
        .unwrap();
}

/// 官方内置自检：把全部 up 迁移在临时内存库上从头跑到尾。
///
/// 这是 crate 推荐的迁移测试入口，覆盖「SQL 本身跑不跑得通」；下面那些测试
/// 覆盖的是目标表的语义，两者互补。
#[test]
fn migrations_validate() {
    migrations().unwrap().validate().unwrap();
}

/// 目录发现的结构性保证：迁移按序号取名、从 1 起连续。
///
/// 「新增文件却忘了登记」这类错误在这里不可能发生——`from_directory` 直接
/// 扫目录，不经过任何手工登记表。这条测试盯的是别一种漂移：有人把子目录
/// 改名成不满足 `{序号}-{名字}` 的形式，或把序号写成不连续。
#[test]
fn migrations_are_discovered_from_the_directory() {
    let mut names: Vec<String> = MIGRATION_DIR
        .dirs()
        .map(|d| d.path().file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    // 按序号排，不按字符串：三位数起 "100-…" 的字典序会落在 "10-…" 之后。
    names.sort_by_key(|name| {
        name.split('-')
            .next()
            .and_then(|n| n.parse::<u32>().ok())
            .unwrap_or(u32::MAX)
    });
    assert_eq!(
        names,
        [
            "01-baseline",
            "02-goals",
            "03-drop-legacy-migrations",
            "04-knowledge",
            "05-source-compilation",
            "06-wiki-maintenance",
            "07-knowledge-maintenance",
            "08-knowledge-repair",
            "09-wiki-workflows",
            "10-chat-approvals",
            "11-chat-generation",
            "12-chat-input-queue",
            "13-chat-summary",
            "14-chat-page-tasks",
            "15-chat-supplements",
            "16-sync-core",
            "17-sync-snapshot-delivery",
            "18-sync-operation-fragments",
            "19-sync-local-vault",
            "20-sync-processor-guard",
            "21-chat-response-input",
            "22-sync-membership-authority",
            "23-provider-key-sealing",
            "24-provider-edit-basis",
            "25-web-search",
            "26-doh-mode",
            "27-sync-source-isolation",
            "28-sync-provider-conflicts",
            "29-sync-gc",
            "30-sync-resnapshot",
            "31-sync-processor-handoff",
            "32-sync-wiki-slug-seen",
            "33-wiki-assets",
            "34-wiki-assets-ledger",
            "35-rule-triggers",
            "36-rule-hit-feedback",
            "37-companion-revisit",
            "38-guidance-feedback",
            "39-deviation-reports",
            "40-prompt-cache-stats",
            "41-skill-bundles",
            "42-network-proxy",
            "43-pruned-tool-results",
            "44-mcp-servers",
            "45-mcp-streamable-http",
            "46-conversation-page-marks",
            "47-mcp-trusted",
            "48-mcp-platform",
            "49-knowledge-ai-summary",
            "50-clip-incubation-gate",
            "51-todo-reminder-fires",
            "52-knowledge-reconsolidation-relations",
            "53-mcp-allow-readonly-auto",
            "54-chat-rule-shadow-screening",
            "55-provider-runtime-active",
            "56-rule-essence",
            "57-habit-nudges",
            "58-habit-page-links",
            "59-sync-wire-seq-hint",
            "60-snapshot-transport",
            "61-wire-rejections",
            "62-wire-last-error",
            "63-relay-v3-review-f5",
            "64-drop-mail-snapshot",
            "65-cognitive-goals",
            "66-goal-compass-nudges",
            "67-goal-chat-conversations",
            "68-goal-plans",
            "69-goal-compass-plan-context",
            "70-named-secrets",
            "71-digest-insight-surfacings",
            "72-mcp-intent-keywords",
            "73-prompt-management",
            "74-knowledge-language-policy",
            "75-analysis-prompt-generation-repair",
            "76-knowledge-artifact-language-repair",
            "77-manual-topic-editing",
            "78-event-digest-readings",
            "79-event-reading-scheduling",
            "80-semantic-goal-compass",
            "81-stalled-resnapshot-progress",
            "82-page-tldr",
            "83-page-tldr-repair",
            "84-wiki-search-index",
            "85-scout-mirror",
            "86-scout-finding-delta",
            "87-scout-research",
            "88-scout-analysis",
            "89-scout-research-drafts",
            "90-sync-export-cache-and-ingress",
            "91-wiki-tags",
            "92-personal-memory",
            "93-memory-strategies",
            "94-personal-memory-content",
            "95-backfill-memory-content",
            "96-memory-extraction-cursor",
            "97-knowledge-synthesis-checkpoints",
            "98-conversation-context-snapshots",
            "99-background-knowledge-queries",
            "100-scout-weekly-reports",
            "101-memory-stage-constraints",
            "102-translation-artifacts",
            "103-sync-recovery-exports",
            "104-sync-owner-processing",
            "105-sync-historical-member-proofs",
            "106-memory-model-artifacts",
            "107-work-item-discussions",
            "108-conversation-recall",
            "109-memory-translation-sync",
            "110-scout-evidence-collection",
            "111-context-checkpoints",
            "112-narrative-memory",
            "113-context-schema-repair",
            "114-chat-rule-verification",
            "115-chat-rule-reading-progress",
            "116-chat-rule-page-evidence",
            "117-chat-rule-findings",
            "118-rule-check-scope",
            "119-chat-rule-reviews",
            "120-rule-page-retries",
            "121-wiki-directory-version",
        ],
        "迁移子目录应形如 {{序号}}-{{名字}}，且序号从 1 起连续"
    );
}

#[test]
fn v91_backfills_and_maintains_normalized_wiki_tags() {
    let mut connection = Connection::open_in_memory().unwrap();
    initialize_test_version(&mut connection, 90).unwrap();
    connection
        .execute(
            "INSERT INTO wiki_pages(
                id,slug,kind,title,summary,content_md,tags,source_event_ids,
                evidence_count,first_seen_at,last_seen_at,status,created_at,updated_at,area
             ) VALUES('p1','topic/p1','topic','P1','','body','[\"Rust\",\"产品\"]','[]',
                      1,'t','t','active','t','t','insight')",
            [],
        )
        .unwrap();
    initialize(&mut connection).unwrap();

    let tags: Vec<String> = connection
        .prepare("SELECT name FROM wiki_tags ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(tags, vec!["Rust", "产品"]);

    connection
        .execute(
            "UPDATE wiki_pages SET tags='[\"Rust\",\"创业\"]' WHERE id='p1'",
            [],
        )
        .unwrap();
    let memberships: Vec<String> = connection
        .prepare("SELECT tag_name FROM wiki_page_tags WHERE page_id='p1' ORDER BY tag_name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(memberships, vec!["Rust", "创业"]);
}

/// 冻结约定与内容归属：基线里不该出现 `goals`。
///
/// `goals` 若混进冻结的基线，新库正常而老库（`user_version >= 1`，基线被
/// 跳过）静默缺表——这是本仓库最阴的失败模式，没有报错。
#[test]
fn baseline_stays_frozen_and_goals_live_in_the_second_migration() {
    let baseline = include_str!("../../migrations/01-baseline/up.sql");
    assert!(
        baseline.contains("CREATE TABLE events"),
        "01-baseline 应是当前 schema 基线"
    );
    assert!(
        !baseline.contains("CREATE TABLE goals"),
        "goals 属于 02-goals，混进冻结的基线会让老库静默少一张表"
    );
}

/// 全部迁移跑完后，版本号就是 `PRAGMA user_version`。
///
/// 这条断言同时是「版本真源只有文件头」的证据：库里没有第二张表在记版本。
#[test]
fn migration_applies_goals_table() {
    let connection = memory_db();
    let version: i64 = connection
        .query_row("PRAGMA main.user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 121, "全部迁移跑完，user_version 应为 121");
    assert_eq!(
        latest_version().unwrap(),
        version,
        "latest_version 必须与迁移目录推导出的 user_version 一致"
    );
}

#[test]
fn mcp_keywords_upgrade_preserves_existing_server_configuration() {
    let mut connection = Connection::open_in_memory().unwrap();
    migrations()
        .unwrap()
        .to_version(&mut connection, 71)
        .unwrap();
    connection
        .execute(
        "INSERT INTO mcp_servers(id,name,transport,command,env_json,trusted,created_at,updated_at)
         VALUES('legacy-mcp','legacy','stdio','fixture','{\"TOKEN\":\"local-value\"}',1,'t','t')",
            [],
        )
        .unwrap();
    initialize(&mut connection).unwrap();
    let (keywords, env_json, trusted): (String, String, bool) = connection
        .query_row(
            "SELECT keywords,env_json,trusted FROM mcp_servers WHERE id='legacy-mcp'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert!(keywords.is_empty());
    assert_eq!(env_json, r#"{"TOKEN":"local-value"}"#);
    assert!(trusted);
}

#[test]
fn v10_history_survives_generation_schema_without_synthetic_runs() {
    let mut connection = Connection::open_in_memory().unwrap();
    migrations()
        .unwrap()
        .to_version(&mut connection, 10)
        .unwrap();
    connection.execute_batch("INSERT INTO conversations(id,title,created_at,updated_at) VALUES('legacy','legacy','t','t');
        WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<1000)
        INSERT INTO messages(id,conversation_id,role,content,created_at)
        SELECT 'message-'||n,'legacy','user','original-'||n,'t' FROM seq;").unwrap();
    let before: String = connection.query_row("SELECT group_concat(id||':'||content,'|') FROM (SELECT id,content FROM messages ORDER BY id)", [], |r| r.get(0)).unwrap();
    initialize(&mut connection).unwrap();
    let after: String = connection.query_row("SELECT group_concat(id||':'||content,'|') FROM (SELECT id,content FROM messages ORDER BY id)", [], |r| r.get(0)).unwrap();
    assert_eq!(before, after);
    let runs: i64 = connection
        .query_row("SELECT COUNT(*) FROM chat_runs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(runs, 0, "old messages never authorize automatic generation");
}

#[test]
fn v27_rebuilds_sync_operations_preserving_rows_and_accepting_isolated() {
    let mut connection = Connection::open_in_memory().unwrap();
    migrations()
        .unwrap()
        .to_version(&mut connection, 26)
        .unwrap();
    // Pre-v27 data: one applied op in the old table (which must survive the
    // v27 DROP/RENAME rebuild). Populate the columns the old schema had.
    connection.execute_batch("INSERT INTO sync_replica(singleton,dataset_id,device_id,stream_id,next_sequence,logical_clock,processor_device_id) VALUES(1,'ds','dev-a','stream-a',1,5,'dev-a');
        INSERT INTO sync_members(device_id,stream_id,active) VALUES('dev-a','stream-a',1);
        INSERT INTO sync_frontiers(origin_stream_id,applied_sequence) VALUES('stream-a',1);
        INSERT INTO sync_operations(op_id,origin_device_id,origin_stream_id,origin_sequence,payload,payload_hash,local,state) VALUES('stream-a:1','dev-a','stream-a',1,'{}','hash',0,'applied');").unwrap();
    initialize(&mut connection).unwrap();
    // Row survived the rebuild.
    let kept: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM sync_operations WHERE op_id='stream-a:1' AND state='applied'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        kept, 1,
        "v27 rebuild must preserve existing sync_operations rows"
    );
    // The new CHECK accepts 'isolated' (and rejects anything outside the set).
    connection.execute("INSERT INTO sync_operations(op_id,origin_device_id,origin_stream_id,origin_sequence,payload,payload_hash,local,state,error_code) VALUES('stream-a:2','dev-a','stream-a',2,'{}','h2',0,'isolated','sync_operation_content_conflict')", []).unwrap();
    let iso: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM sync_operations WHERE state='isolated'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(iso, 1);
    let bad = connection.execute("INSERT INTO sync_operations(op_id,origin_device_id,origin_stream_id,origin_sequence,payload,payload_hash,local,state) VALUES('stream-a:3','dev-a','stream-a',3,'{}','h3',0,'bogus')", []);
    assert!(
        bad.is_err(),
        "state outside the CHECK set must still be rejected"
    );
    // The rebuilt unique identity constraint is intact.
    let dup = connection.execute("INSERT INTO sync_operations(op_id,origin_device_id,origin_stream_id,origin_sequence,payload,payload_hash,local,state) VALUES('other:1','dev-a','stream-a',1,'{}','h4',0,'applied')", []);
    assert!(
        dup.is_err(),
        "UNIQUE(origin_stream_id,origin_sequence) must survive the rebuild"
    );
}

#[test]
fn v28_rebuilds_sync_provider_versions_preserving_rows_and_accepting_dismissed() {
    let mut connection = Connection::open_in_memory().unwrap();
    migrations()
        .unwrap()
        .to_version(&mut connection, 27)
        .unwrap();
    // Pre-v28 data: one applied and one conflicted revision, both of which
    // must survive the DROP/RENAME rebuild with their ciphertext intact.
    connection.execute_batch("INSERT INTO sync_provider_versions(revision_id,base_revision,sender_device_id,content_hash,encrypted_envelope,state) VALUES('rev-applied',NULL,'dev-a','hash-a',x'01','applied'),('rev-conflict','rev-applied','dev-b','hash-b',x'0203','conflict');").unwrap();
    initialize(&mut connection).unwrap();
    let kept: i64 = connection.query_row("SELECT COUNT(*) FROM sync_provider_versions WHERE (revision_id='rev-applied' AND state='applied' AND encrypted_envelope=x'01') OR (revision_id='rev-conflict' AND state='conflict' AND encrypted_envelope=x'0203')",[],|r|r.get(0)).unwrap();
    assert_eq!(
        kept, 2,
        "v28 rebuild must preserve existing sync_provider_versions rows"
    );
    // 'dismissed' is now accepted; states outside the set are still rejected.
    connection
        .execute(
            "UPDATE sync_provider_versions SET state='dismissed' WHERE revision_id='rev-conflict'",
            [],
        )
        .unwrap();
    let dismissed: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM sync_provider_versions WHERE state='dismissed'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(dismissed, 1);
    let bad = connection.execute("INSERT INTO sync_provider_versions(revision_id,base_revision,sender_device_id,content_hash,encrypted_envelope,state) VALUES('rev-bogus',NULL,'dev-a','h',x'01','bogus')", []);
    assert!(
        bad.is_err(),
        "state outside the CHECK set must still be rejected"
    );
}

#[test]
fn v14_queue_entries_keep_their_eligibility_when_supplement_fields_are_added() {
    let mut connection = Connection::open_in_memory().unwrap();
    migrations()
        .unwrap()
        .to_version(&mut connection, 14)
        .unwrap();
    connection.execute_batch("INSERT INTO conversations(id,title,created_at,updated_at) VALUES('queue-legacy','queue','t','t');
        INSERT INTO messages(id,conversation_id,role,content,created_at) VALUES
          ('pending-input','queue-legacy','user','pending original','t'),
          ('withdrawn-input','queue-legacy','user','withdrawn original','t'),
          ('started-input','queue-legacy','user','started original','t');
        INSERT INTO chat_runs(id,request_key,conversation_id,input_message_id,input_hash,status,executor_id,lease_until,created_at,updated_at)
          VALUES('old-run','old-request','queue-legacy','started-input','basis','completed','old-owner','t','t','t');
        INSERT INTO chat_input_queue(conversation_id,input_message_id,status,run_id,created_at,updated_at) VALUES
          ('queue-legacy','pending-input','pending',NULL,'t','t'),
          ('queue-legacy','withdrawn-input','withdrawn',NULL,'t','t'),
          ('queue-legacy','started-input','started','old-run','t','t');
        INSERT INTO chat_queue_dispatch(conversation_id,paused,updated_at) VALUES('queue-legacy',1,'t');").unwrap();
    let before: String = connection.query_row("SELECT group_concat(id||':'||content,'|') FROM (SELECT id,content FROM messages ORDER BY id)", [], |r| r.get(0)).unwrap();
    initialize(&mut connection).unwrap();
    let after: String = connection.query_row("SELECT group_concat(id||':'||content,'|') FROM (SELECT id,content FROM messages ORDER BY id)", [], |r| r.get(0)).unwrap();
    assert_eq!(before, after);
    let states: String = connection.query_row("SELECT group_concat(status||':'||mode,'|') FROM (SELECT status,mode FROM chat_input_queue ORDER BY id)", [], |r| r.get(0)).unwrap();
    assert_eq!(states, "pending:next|withdrawn:next|started:next");
    let plain: i64 = connection.query_row("SELECT count(*) FROM chat_input_queue WHERE input_basis IS NULL AND context_json='{}' AND defer_reason IS NULL AND target_run_id IS NULL", [], |r| r.get(0)).unwrap();
    assert_eq!(plain, 3, "migration must not infer supplement intent");
    let preserved: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM chat_input_queue WHERE input_message_id='started-input' AND run_id='old-run') AND EXISTS(SELECT 1 FROM chat_queue_dispatch WHERE conversation_id='queue-legacy' AND paused=1)", [], |r| r.get(0)).unwrap();
    assert!(preserved);
}

#[test]
fn v9_chat_history_and_pending_proposals_remain_unapproved() {
    let mut connection = Connection::open_in_memory().unwrap();
    migrations()
        .unwrap()
        .to_version(&mut connection, 9)
        .unwrap();
    connection.execute_batch("INSERT INTO conversations(id,title,created_at,updated_at) VALUES('old-conv','旧会话','t','t');
        INSERT INTO messages(id,conversation_id,role,content,created_at) VALUES('old-message','old-conv','user','原始消息不变','t');
        INSERT INTO rules(id,content,status,created_at,updated_at,conversation_id) VALUES('old-rule','旧规则草稿','pending','t','t','old-conv');
        INSERT INTO pending_actions(id,conversation_id,action,args_json,created_at) VALUES('old-action','old-conv','create_todo','{\"title\":\"旧草稿\"}','t');").unwrap();
    initialize(&mut connection).unwrap();
    let content: String = connection
        .query_row(
            "SELECT content FROM messages WHERE id='old-message'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(content, "原始消息不变");
    for table in ["rules", "pending_actions"] {
        let (status, version): (String, i64) = connection
            .query_row(
                &format!("SELECT status,review_version FROM {table}"),
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((status, version), ("pending".into(), 1));
    }
    let decisions: i64 = connection
        .query_row("SELECT COUNT(*) FROM chat_proposal_decisions", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(decisions, 0);
}

#[test]
fn v49_proposals_gain_empty_summary_column_without_touching_rows() {
    let mut connection = Connection::open_in_memory().unwrap();
    migrations()
        .unwrap()
        .to_version(&mut connection, 48)
        .unwrap();
    connection.execute("INSERT INTO knowledge_proposals(id,dedupe_key,target_slug,kind,title,content_md,reason,created_at)
        VALUES ('v49','v49','method/old','method','旧建议','旧正文','manual','2026-10-18')", []).unwrap();
    initialize(&mut connection).unwrap();
    let summary: String = connection
        .query_row(
            "SELECT summary FROM knowledge_proposals WHERE id='v49'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        summary, "",
        "迁移只加列：存量建议摘要为空，应用时退回正文预览"
    );
}

#[test]
fn existing_v4_proposals_keep_manual_ownership_after_upgrade() {
    let mut connection = Connection::open_in_memory().unwrap();
    migrations()
        .unwrap()
        .to_version(&mut connection, 4)
        .unwrap();
    connection.execute("INSERT INTO knowledge_proposals(id,dedupe_key,target_slug,kind,title,content_md,reason,created_at)
        VALUES ('old','old','method/old','method','旧建议','旧正文','manual','2026-09-29')", []).unwrap();
    initialize(&mut connection).unwrap();
    let origin: String = connection
        .query_row(
            "SELECT origin FROM knowledge_proposals WHERE id='old'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(origin, "manual");
}

#[test]
fn v7_derivatives_keep_unknown_revision_bases_after_upgrade() {
    let mut connection = Connection::open_in_memory().unwrap();
    migrations()
        .unwrap()
        .to_version(&mut connection, 7)
        .unwrap();
    connection.execute("INSERT INTO wiki_pages(id,slug,kind,title,content_md,first_seen_at,last_seen_at,created_at,updated_at) VALUES('parent','topic/parent','topic','父知识','人工正文','t','t','t','t')",[]).unwrap();
    connection.execute("INSERT INTO wiki_pages(id,slug,kind,title,content_md,based_on,area,first_seen_at,last_seen_at,created_at,updated_at) VALUES('child','der/child','derivative','旧产物','旧正文','topic/parent','derivative','t','t','t','t')",[]).unwrap();
    initialize(&mut connection).unwrap();
    let row: (String, Option<String>) = connection
        .query_row(
            "SELECT upstream_id,basis FROM knowledge_dependencies WHERE page_id='child'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(row, ("parent".into(), None));
    let text: String = connection
        .query_row(
            "SELECT content_md FROM wiki_pages WHERE id='child'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(text, "旧正文");
    assert!(
        connection
            .execute(
                "UPDATE knowledge_dependencies SET upstream_id='child' WHERE page_id='child'",
                []
            )
            .is_err()
    );
}

/// 旧迁移链留下的 `schema_migrations` 表必须已被 v3 删掉。
///
/// 它声称「1–31」而迁移已重新编号，留着会误导所有后来打开库的人；基线里
/// 仍建着它是因为基线冻结、不得改，所以只能在 v3 里删——这也正是「只追加、
/// 不改历史」的意义：新库走完 v1 建、v3 删，与老库终态一致。
#[test]
fn legacy_version_table_is_gone() {
    let connection = memory_db();
    let count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type='table' AND name='schema_migrations'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        count, 0,
        "版本状态只该记在 PRAGMA user_version 上，不该再有 schema_migrations 表"
    );
}

/// 触发器 SQL 里的上限是硬编码字面量（SQL 无法引用 Rust 常量），而报错文案
/// 用的是 [`crate::storage::MAX_ACTIVE_GOALS`]。两处若漂移，用户会看到
/// 「已达 4 条上限」却连第 4 条都加不进去。这条测试把漂移变成编译期就红。
#[test]
fn trigger_cap_literal_matches_the_error_message_constant() {
    let goals_sql = include_str!("../../migrations/02-goals/up.sql");
    let needle = format!(">= {}", crate::storage::MAX_ACTIVE_GOALS);
    assert_eq!(
        goals_sql.matches(&needle).count(),
        2,
        "两个触发器都应按 MAX_ACTIVE_GOALS 封顶；若你改了上限，\
         改 `goals.rs` 常量后忘了同步 \
         `migrations/02-goals/up.sql` 里的触发器字面量，这里会失败"
    );
}

#[test]
fn cap_rejects_fourth_active_goal() {
    let connection = memory_db();
    for (id, phase) in [("a", "near"), ("b", "near"), ("c", "long")] {
        insert(&connection, id, phase, "active");
    }
    let err = connection
        .execute(
            "INSERT INTO goals(id, content, phase, status, created_at, updated_at)
             VALUES ('d', 'x', 'mid', 'active', 't', 't')",
            [],
        )
        .unwrap_err();
    assert!(
        err.to_string().contains(ACTIVE_GOAL_LIMIT_REACHED),
        "应因上限被拒，实际: {err}"
    );
}

/// 复活已归档目标走 UPDATE 路径，只挡 INSERT 的实现会漏掉这里。
#[test]
fn cap_also_guards_the_reactivate_update_path() {
    let connection = memory_db();
    for (id, phase) in [("a", "near"), ("b", "near"), ("c", "long")] {
        insert(&connection, id, phase, "active");
    }
    insert(&connection, "d", "mid", "paused");

    let err = connection
        .execute("UPDATE goals SET status='active' WHERE id='d'", [])
        .unwrap_err();
    assert!(
        err.to_string().contains(ACTIVE_GOAL_LIMIT_REACHED),
        "复活路径也应受上限约束，实际: {err}"
    );
    assert_eq!(active_count(&connection), 3);
}

/// 上限满时编辑活跃目标正文不得被误判为第四条。
#[test]
fn editing_a_live_goal_does_not_trip_the_cap() {
    let connection = memory_db();
    for (id, phase) in [("a", "near"), ("b", "near"), ("c", "long")] {
        insert(&connection, id, phase, "active");
    }
    connection
        .execute("UPDATE goals SET content='改了' WHERE id='a'", [])
        .unwrap();
    let content: String = connection
        .query_row("SELECT content FROM goals WHERE id='a'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(content, "改了");
}

#[test]
fn archiving_frees_a_slot_but_keeps_history() {
    let connection = memory_db();
    for (id, phase) in [("a", "near"), ("b", "near"), ("c", "long")] {
        insert(&connection, id, phase, "active");
    }
    connection
        .execute(
            "UPDATE goals SET status='paused', superseded_at='t1' WHERE id='a'",
            [],
        )
        .unwrap();
    insert(&connection, "d", "mid", "active");
    assert_eq!(active_count(&connection), 3);
    assert_eq!(superseded_count(&connection), 1);
}

/// phase 是标签：同一阶段可以有多条活跃目标。
#[test]
fn phase_is_a_label_not_a_slot() {
    let connection = memory_db();
    insert(&connection, "a", "near", "active");
    insert(&connection, "b", "near", "active");
    let n: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM goals WHERE status='active' AND phase='near'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(n, 2);
}

fn active_count(connection: &Connection) -> i64 {
    connection
        .query_row(
            "SELECT COUNT(*) FROM goals WHERE status='active'",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

fn superseded_count(connection: &Connection) -> i64 {
    connection
        .query_row(
            "SELECT COUNT(*) FROM goals WHERE status='paused'",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

/// 迁移 63 在老库上的行为：重建两张表必须**一行不丢**。
///
/// 这两张表的重建都属于「主键/约束改变只能重建」的情形，而重建 = CREATE + COPY +
/// DROP + RENAME：顺序错一步（先 DROP 后 COPY）、外键没延后校验、或者忘记把审计列
/// 抄过去，都只会表现为「升级后数据静默变少」，没有任何报错。所以这里在 v62 上
/// 真造出在途分片与死信审计行，再跑到最新版逐行比对。
#[test]
fn v63_table_rebuilds_keep_blob_snapshots_and_rejection_audit() {
    let mut connection = Connection::open_in_memory().unwrap();
    migrations()
        .unwrap()
        .to_version(&mut connection, 62)
        .unwrap();
    connection
        .execute_batch(
            "INSERT INTO sync_snapshots(id,source_device_id,key_version,manifest,state,transport,blob_id)
               VALUES('snap-inflight','dev-peer',3,NULL,'staging','blob','blob-0123456789abcdef');
             INSERT INTO sync_snapshot_target(singleton,snapshot_id) VALUES(1,'snap-inflight');
             INSERT INTO sync_snapshot_chunks(snapshot_id,chunk_index,encrypted_chunk,plaintext_hash)
               VALUES('snap-inflight',0,x'00ff','hash-0'),('snap-inflight',1,x'01ff','hash-1');
             INSERT INTO sync_wire_rejections(mail_id,mailbox_id,sender_mailbox_id,message_id,attempts,last_error,first_seen_at,last_seen_at,dropped_at)
               VALUES('42','mb-owner','mb-sender','snapshot-start:abc',3,'sync_relay_payload_invalid',1000,2000,3000);",
        )
        .unwrap();
    initialize(&mut connection).unwrap();

    let snapshot: (String, String, String, i64) = connection
        .query_row(
            "SELECT s.state,s.transport,s.blob_id,(SELECT COUNT(*) FROM sync_snapshot_chunks c WHERE c.snapshot_id=s.id)
               FROM sync_snapshots s WHERE s.id='snap-inflight'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        snapshot,
        (
            "staging".to_string(),
            "blob".to_string(),
            "blob-0123456789abcdef".to_string(),
            2
        ),
        "在途分片与外键关系不能在重建中丢失"
    );
    let closed: Option<i64> = connection
        .query_row(
            "SELECT blob_closed_at FROM sync_snapshots WHERE id='snap-inflight'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(closed, None, "老行没有回收记录：等下一拍补关一次");

    // m10-a：接收侧的 transport 现在与导出侧一样只认两个值。
    let bad = connection.execute(
        "INSERT INTO sync_snapshots(id,source_device_id,key_version,manifest,state,transport,blob_id)
           VALUES('snap-bogus','dev-peer',3,NULL,'staging','carrier-pigeon',NULL)",
        [],
    );
    assert!(bad.is_err(), "非法 transport 必须被 CHECK 拒绝");

    // m5：同一 mail_id 属于两个信箱时是两行，互不继承计数。
    connection
        .execute_batch(
            "INSERT INTO sync_wire_rejections(mail_id,mailbox_id,sender_mailbox_id,message_id,attempts,last_error,first_seen_at,last_seen_at)
               VALUES('42','mb-repaired','mb-sender','',1,'sync_relay_payload_invalid',4000,4000);",
        )
        .unwrap();
    let rows: String = connection
        .query_row(
            "SELECT group_concat(mailbox_id||':'||attempts||':'||COALESCE(dropped_at,-1),'|')
               FROM (SELECT mailbox_id,attempts,dropped_at FROM sync_wire_rejections ORDER BY mailbox_id)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        rows, "mb-owner:3:3000|mb-repaired:1:-1",
        "重新配对后新信箱的第一封信不能继承旧信箱的拒绝次数与表态"
    );
}

/// 迁移 65：认知型目标扩展（切片字段 + 三态生命周期 + 活跃目标上限）
#[test]
fn v65_cognitive_goals_migration_keeps_data_and_updates_status() {
    let mut connection = Connection::open_in_memory().unwrap();
    migrations()
        .unwrap()
        .to_version(&mut connection, 64)
        .unwrap();

    // 在 v64 老库插入活跃和已归档 (superseded) 目标
    connection
        .execute_batch(
            "INSERT INTO goals(id, content, phase, status, created_at, updated_at, superseded_at)
             VALUES('g-active', '老活跃目标', 'near', 'active', 't1', 't1', NULL);
             INSERT INTO goals(id, content, phase, status, created_at, updated_at, superseded_at)
             VALUES('g-archived', '老归档目标', 'long', 'superseded', 't0', 't1', 't1');",
        )
        .unwrap();

    // 只升到 v65 为止：v68 的存量清理会删除全部 goals 行（2026-11-04
    // 定案不做历史兼容），若升到最新，这条「迁移 65 保留数据」的断言
    // 将失去观察对象。跨代清理由 v68 专项测试覆盖。
    migrations()
        .unwrap()
        .to_version(&mut connection, 65)
        .unwrap();

    let version: i64 = connection
        .query_row("PRAGMA main.user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 65);

    // 验证原有的 superseded 状态已平滑变为 paused，且切片列为 NULL
    let (status, why, focus, blocker, criteria): (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = connection
        .query_row(
            "SELECT status, why, current_focus, blocker, done_criteria FROM goals WHERE id='g-archived'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(status, "paused");
    assert!(why.is_none() && focus.is_none() && blocker.is_none() && criteria.is_none());

    // 验证活跃目标仍为 active
    let active_status: String = connection
        .query_row("SELECT status FROM goals WHERE id='g-active'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(active_status, "active");

    // 验证切片列可更新
    connection
        .execute(
            "UPDATE goals SET why='核心价值', current_focus='推进切片', blocker='无', done_criteria='测试全绿' WHERE id='g-active'",
            [],
        )
        .unwrap();
    let (why, focus): (Option<String>, Option<String>) = connection
        .query_row(
            "SELECT why, current_focus FROM goals WHERE id='g-active'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(why.as_deref(), Some("核心价值"));
    assert_eq!(focus.as_deref(), Some("推进切片"));

    // 验证 CHECK 约束：不允许写入 superseded，允许写入 completed
    let err = connection.execute(
        "INSERT INTO goals(id, content, phase, status, created_at, updated_at, superseded_at)
         VALUES('g-invalid', '非法状态', 'near', 'superseded', 't2', 't2', 't2')",
        [],
    );
    assert!(err.is_err(), "v65 库不能再写入 status='superseded'");

    connection
        .execute(
            "INSERT INTO goals(id, content, phase, status, created_at, updated_at, superseded_at)
             VALUES('g-completed', '已达成', 'mid', 'completed', 't2', 't2', 't2')",
            [],
        )
        .unwrap();

    // 验证活跃上限触发器（已有一条 g-active，再插入 2 条后到 3 条，第 4 条被拒绝）
    connection
        .execute(
            "INSERT INTO goals(id, content, phase, status, created_at, updated_at)
             VALUES('g-2', '目标2', 'near', 'active', 't2', 't2')",
            [],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO goals(id, content, phase, status, created_at, updated_at)
             VALUES('g-3', '目标3', 'mid', 'active', 't2', 't2')",
            [],
        )
        .unwrap();

    let err_insert = connection
        .execute(
            "INSERT INTO goals(id, content, phase, status, created_at, updated_at)
             VALUES('g-4', '目标4', 'long', 'active', 't2', 't2')",
            [],
        )
        .unwrap_err();
    assert!(err_insert.to_string().contains(ACTIVE_GOAL_LIMIT_REACHED));

    // 验证复活（UPDATE status='active'）也会受触发器拦截
    let err_update = connection
        .execute("UPDATE goals SET status='active' WHERE id='g-archived'", [])
        .unwrap_err();
    assert!(err_update.to_string().contains(ACTIVE_GOAL_LIMIT_REACHED));
}

#[test]
fn v66_goal_compass_nudges_table_created() {
    let mut connection = Connection::open_in_memory().unwrap();
    initialize(&mut connection).unwrap();

    let version: i64 = connection
        .query_row("PRAGMA main.user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, latest_version().unwrap());

    // 插入活跃目标和关联 nudge
    connection
        .execute(
            "INSERT INTO goals(id, content, phase, status, created_at, updated_at)
             VALUES('g-1', '测试目标', 'near', 'active', 't0', 't0')",
            [],
        )
        .unwrap();

    connection
        .execute(
            "INSERT INTO goal_compass_nudges(id, goal_id, goal_content, current_focus, stalled_days, recent_topics, status, created_at)
             VALUES('n-1', 'g-1', '测试目标', '首要抓手', 4, '琐事 A, 琐事 B', 'pending', 't1')",
            [],
        )
        .unwrap();

    let count: i64 = connection
        .query_row(
            "SELECT count(*) FROM goal_compass_nudges WHERE status='pending'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn v67_goal_chat_conversations_column_added() {
    let mut connection = Connection::open_in_memory().unwrap();
    initialize(&mut connection).unwrap();

    let version: i64 = connection
        .query_row("PRAGMA main.user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, latest_version().unwrap());

    // 普通会话旧行保持 NULL goal_id
    connection
        .execute(
            "INSERT INTO conversations(id, title, assistant_mode, created_at, updated_at)
             VALUES('c-plain', '普通会话', 'personal_secretary', 't0', 't0')",
            [],
        )
        .unwrap();
    let goal_id: Option<String> = connection
        .query_row(
            "SELECT goal_id FROM conversations WHERE id='c-plain'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(goal_id, None);

    // goal_mentor 会话可带 goal_id，且外键约束生效（引用不存在的目标被拒）
    connection
        .execute(
            "INSERT INTO goals(id, content, phase, status, created_at, updated_at)
             VALUES('g-1', '测试目标', 'near', 'active', 't0', 't0')",
            [],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO conversations(id, title, goal_id, assistant_mode, created_at, updated_at)
             VALUES('c-goal', '目标讨论', 'g-1', 'goal_mentor', 't1', 't1')",
            [],
        )
        .unwrap();

    let err = connection
        .execute(
            "INSERT INTO conversations(id, title, goal_id, assistant_mode, created_at, updated_at)
             VALUES('c-bad', '坏引用', 'g-missing', 'goal_mentor', 't2', 't2')",
            [],
        )
        .unwrap_err();
    assert!(err.to_string().contains("FOREIGN KEY"));

    // 部分索引存在（供 find_goal_chat_conversation 查询使用）
    let index_count: i64 = connection
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='index' AND name='idx_conversations_goal'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(index_count, 1);
}

/// 迁移 68：长程计划（goal_plans）与步骤挂接（goals.plan_id/step_index）。
/// 定案不做历史兼容：存量目标在迁移时清除，会话外键先解绑，保证无孤立引用。
#[test]
fn v68_goal_plans_migration_purges_legacy_goals_without_orphans() {
    let mut connection = Connection::open_in_memory().unwrap();
    migrations()
        .unwrap()
        .to_version(&mut connection, 67)
        .unwrap();
    // v67 老库：活跃目标 + 目标讨论会话 + 待处理偏离提醒。
    connection
        .execute_batch(
            "INSERT INTO goals(id, content, phase, status, created_at, updated_at)
             VALUES('g-old', '旧目标', 'near', 'active', 't1', 't1');
             INSERT INTO conversations(id, title, goal_id, assistant_mode, created_at, updated_at)
             VALUES('c-goal', '目标讨论', 'g-old', 'goal_mentor', 't1', 't1');
             INSERT INTO goal_compass_nudges(id, goal_id, goal_content, current_focus, stalled_days, recent_topics, status, created_at)
             VALUES('n-old', 'g-old', '旧目标', '抓手', 4, '话题', 'pending', 't1');",
        )
        .unwrap();

    // 只升到 v68 为止：这条测试盯的是迁移 68 的存量清理与列扩展，
    // 之后的代际（如 v69）不再影响它的断言对象。
    migrations()
        .unwrap()
        .to_version(&mut connection, 68)
        .unwrap();

    let version: i64 = connection
        .query_row("PRAGMA main.user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 68);

    // 存量已清：目标为空、提醒为空、会话 goal_id 已解绑——无孤立引用。
    let goals: i64 = connection
        .query_row("SELECT count(*) FROM goals", [], |r| r.get(0))
        .unwrap();
    assert_eq!(goals, 0);
    let nudges: i64 = connection
        .query_row("SELECT count(*) FROM goal_compass_nudges", [], |r| r.get(0))
        .unwrap();
    assert_eq!(nudges, 0);
    let dangling: i64 = connection
        .query_row(
            "SELECT count(*) FROM conversations WHERE goal_id IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(dangling, 0, "会话 goal_id 先解绑，不留孤立引用");
    let convo_mode: String = connection
        .query_row(
            "SELECT assistant_mode FROM conversations WHERE id='c-goal'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(convo_mode, "goal_mentor", "会话本身保留，仅解绑目标");

    // 新表与新列可用：计划整行 + 步骤挂接（可空列回填）。
    connection
        .execute(
            "INSERT INTO goal_plans(id, intent_text, vision, assumptions, status, created_at, updated_at)
             VALUES('p-1', '三年内月入十万', '', '[]', 'active', 't2', 't2')",
            [],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO goals(id, content, phase, status, created_at, updated_at, plan_id, step_index)
             VALUES('g-new', '第一步', 'near', 'active', 't2', 't2', 'p-1', 1)",
            [],
        )
        .unwrap();
    let (pid, idx): (Option<String>, Option<i64>) = connection
        .query_row(
            "SELECT plan_id, step_index FROM goals WHERE id='g-new'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(pid.as_deref(), Some("p-1"));
    assert_eq!(idx, Some(1));
}

/// 迁移 69：航向校准提醒携带计划层上下文（纯本地表，加可空列）。
#[test]
fn v69_compass_nudges_gain_plan_context_columns() {
    let mut connection = Connection::open_in_memory().unwrap();
    migrations()
        .unwrap()
        .to_version(&mut connection, 68)
        .unwrap();
    connection
        .execute(
            "INSERT INTO goals(id, content, phase, status, created_at, updated_at)
             VALUES('g-x', '挂靠目标', 'near', 'active', 't1', 't1')",
            [],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO goal_compass_nudges(id, goal_id, goal_content, current_focus, stalled_days, recent_topics, status, created_at)
             VALUES('n-legacy', 'g-x', '旧提醒', '抓手', 4, '话题', 'pending', 't1')",
            [],
        )
        .unwrap();

    initialize(&mut connection).unwrap();
    let version: i64 = connection
        .query_row("PRAGMA main.user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, latest_version().unwrap());

    // 旧行两列回填为 NULL；新行可携带计划上下文。
    let (plan_id, plan_intent): (Option<String>, Option<String>) = connection
        .query_row(
            "SELECT plan_id, plan_intent FROM goal_compass_nudges WHERE id='n-legacy'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(plan_id.is_none() && plan_intent.is_none());
    connection
        .execute(
            "INSERT INTO goals(id, content, phase, status, created_at, updated_at)
             VALUES('g-y', '挂靠目标二', 'near', 'active', 't2', 't2')",
            [],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO goal_compass_nudges(id, goal_id, goal_content, current_focus, stalled_days, recent_topics, status, created_at, plan_id, plan_intent)
             VALUES('n-plan', 'g-y', '步骤', '抓手', 5, '话题', 'pending', 't2', 'p-1', '三年十个月入十万')",
            [],
        )
        .unwrap();
    let (pid, intent): (Option<String>, Option<String>) = connection
        .query_row(
            "SELECT plan_id, plan_intent FROM goal_compass_nudges WHERE id='n-plan'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(pid.as_deref(), Some("p-1"));
    assert_eq!(intent.as_deref(), Some("三年十个月入十万"));
}

#[test]
fn knowledge_language_upgrade_preserves_legacy_prompt_tasks_and_immutable_bundles() {
    let mut connection = Connection::open_in_memory().unwrap();
    initialize_test_version(&mut connection, 73).unwrap();
    connection.execute("INSERT INTO prompt_bundles VALUES('old-bundle','background_task','old-reading','zh-Hans','zh-Hans','{\"mode\":\"knowledge\"}','zh-Hans',1,'prompts-v1','locale-v1','render-v1',?1,'original-time')",["a".repeat(64)]).unwrap();
    connection
        .execute(
            "INSERT INTO prompt_reading_tasks VALUES('snapshot','v1','old-bundle','old-strategy')",
            [],
        )
        .unwrap();
    initialize(&mut connection).unwrap();
    let saved: (String, String, i64) = connection
        .query_row(
            "SELECT bundle_id,strategy,policy_generation FROM prompt_reading_tasks",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(saved, ("old-bundle".into(), "old-strategy".into(), 0));
    assert!(
        connection
            .execute("UPDATE prompt_reading_tasks SET strategy='new'", [])
            .is_err()
    );
    assert!(
        connection
            .execute("UPDATE prompt_bundles SET created_at='new-time'", [])
            .is_err()
    );
    let saved: String = connection
        .query_row("SELECT created_at FROM prompt_bundles", [], |r| r.get(0))
        .unwrap();
    assert_eq!(saved, "original-time");
}

#[test]
fn early_v74_missing_analysis_generation_is_repaired_without_resetting_jobs() {
    let mut connection = Connection::open_in_memory().unwrap();
    initialize_test_version(&mut connection, 74).unwrap();
    connection.execute_batch("ALTER TABLE analysis_jobs DROP COLUMN prompt_generation;
        INSERT INTO events(id,raw_text,recorded_at,occurred_at,source,status,created_at,updated_at) VALUES('legacy-event','原文保留','t','t','manual','pending','t','t');
        INSERT INTO analysis_jobs(id,event_id,status,attempts,last_error,available_at,created_at,updated_at) VALUES('legacy-job','legacy-event','retry',3,'old diagnostic','t','t','t');").unwrap();
    initialize(&mut connection).unwrap();
    let state: (i64,String,i64,String,String) = connection.query_row(
        "SELECT j.prompt_generation,j.status,j.attempts,j.last_error,e.raw_text FROM analysis_jobs j JOIN events e ON e.id=j.event_id WHERE j.id='legacy-job'",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).unwrap();
    assert_eq!(
        state,
        (
            0,
            "retry".into(),
            3,
            "old diagnostic".into(),
            "原文保留".into()
        )
    );
    connection
        .execute(
            "UPDATE analysis_jobs SET prompt_generation=7 WHERE id='legacy-job'",
            [],
        )
        .unwrap();
    initialize(&mut connection).unwrap();
    assert_eq!(
        connection
            .query_row(
                "SELECT prompt_generation FROM analysis_jobs WHERE id='legacy-job'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        7
    );
}

#[test]
fn current_v74_analysis_generation_survives_repair_upgrade() {
    let mut connection = Connection::open_in_memory().unwrap();
    initialize_test_version(&mut connection, 74).unwrap();
    connection.execute_batch("INSERT INTO events(id,raw_text,recorded_at,occurred_at,source,status,created_at,updated_at) VALUES('e','original','t','t','manual','pending','t','t');
        INSERT INTO analysis_jobs(id,event_id,prompt_generation,available_at,created_at,updated_at) VALUES('j','e',9,'t','t','t');").unwrap();
    initialize(&mut connection).unwrap();
    assert_eq!(
        connection
            .query_row(
                "SELECT prompt_generation FROM analysis_jobs WHERE id='j'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        9
    );
}

#[test]
fn early_v74_foreground_upgrade_allows_worker_claim_and_requeue_generation() {
    let path =
        std::env::temp_dir().join(format!("elsewhen-v74-repair-{}.db", uuid::Uuid::new_v4()));
    {
        let mut connection = Connection::open(&path).unwrap();
        initialize_test_version(&mut connection, 74).unwrap();
        connection.execute_batch("ALTER TABLE analysis_jobs DROP COLUMN prompt_generation;
          INSERT INTO events(id,raw_text,recorded_at,occurred_at,source,status,created_at,updated_at) VALUES('event','original event','t','t','manual','pending','t','t');
          INSERT INTO analysis_jobs(id,event_id,available_at,created_at,updated_at) VALUES('job','event','2000-01-01','t','t');").unwrap();
    }
    assert!(
        crate::storage::Store::open_background(&path)
            .unwrap()
            .is_none()
    );
    let store = crate::storage::Store::open(&path).unwrap();
    store.register_prompts().unwrap();
    let job = store.claim_analysis_job().unwrap().unwrap();
    assert_eq!(job.raw_text, "original event");
    let first = store.analysis_prompt_bundle(&job.id).unwrap();
    store.fail_analysis(&job, "fixture").unwrap();
    assert!(store.requeue_event_analysis(&job.event_id).unwrap());
    let second = store.claim_analysis_job().unwrap().unwrap();
    let second_bundle = store.analysis_prompt_bundle(&second.id).unwrap();
    assert_ne!(first, second_bundle);
    let generation: i64 = store
        .connection
        .query_row(
            "SELECT prompt_generation FROM analysis_jobs WHERE id='job'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(generation, 1);
    assert!(
        crate::storage::Store::open_background(&path)
            .unwrap()
            .is_some()
    );
    drop(store);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn early_v75_missing_artifact_languages_upgrades_without_rewriting_analysis() {
    let path = std::env::temp_dir().join(format!(
        "elsewhen-artifact-repair-{}.db",
        uuid::Uuid::new_v4()
    ));
    {
        let mut connection = Connection::open(&path).unwrap();
        initialize_test_version(&mut connection, 75).unwrap();
        connection.execute_batch("DROP TABLE knowledge_artifact_languages;
          INSERT INTO events(id,raw_text,recorded_at,occurred_at,source,status,created_at,updated_at) VALUES('e','保留原文','t','t','manual','pending','t','t');
          INSERT INTO analysis_jobs(id,event_id,prompt_generation,available_at,created_at,updated_at) VALUES('j','e',4,'2000-01-01','t','t');").unwrap();
    }
    assert!(
        crate::storage::Store::open_background(&path)
            .unwrap()
            .is_none()
    );
    let store = crate::storage::Store::open(&path).unwrap();
    let job = store.claim_analysis_job().unwrap().unwrap();
    store.complete_analysis(&job, "fixture", "{}").unwrap();
    assert_eq!(
        store
            .connection
            .query_row("SELECT status FROM analysis_jobs WHERE id='j'", [], |r| {
                r.get::<_, String>(0)
            })
            .unwrap(),
        "succeeded"
    );
    assert_eq!(
        store
            .connection
            .query_row(
                "SELECT prompt_generation FROM analysis_jobs WHERE id='j'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        4
    );
    assert_eq!(
        store
            .connection
            .query_row("SELECT raw_text FROM events WHERE id='e'", [], |r| r
                .get::<_, String>(0))
            .unwrap(),
        "保留原文"
    );
    assert!(
        crate::storage::Store::open_background(&path)
            .unwrap()
            .is_some()
    );
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn early_v97_missing_checkpoint_columns_are_repaired_without_losing_rows() {
    let mut connection = Connection::open_in_memory().unwrap();
    initialize_test_version(&mut connection, 97).unwrap();
    connection
        .execute_batch(
            "ALTER TABLE knowledge_synthesis_checkpoints DROP COLUMN error;
             ALTER TABLE knowledge_synthesis_checkpoints DROP COLUMN attempts;
             INSERT INTO knowledge_synthesis_checkpoints(task_key,node_key,node_type,content_hash,payload,status,updated_at)
             VALUES('t1','page','page-summary','h1','{}','building','2026-11-26T00:00:00Z');",
        )
        .unwrap();
    initialize(&mut connection).unwrap();
    let row: (String, i64, Option<String>) = connection
        .query_row(
            "SELECT status, attempts, error FROM knowledge_synthesis_checkpoints WHERE task_key='t1' AND node_key='page'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(row, ("building".into(), 0, None));
}

#[test]
fn manual_topic_upgrade_preserves_identity_and_imported_sources_stay_readonly() {
    let mut connection = Connection::open_in_memory().unwrap();
    initialize_test_version(&mut connection, 76).unwrap();
    for (id, slug, reason, url) in [
        ("manual", "note-legacy", "用户粘贴文本导入", None),
        ("imported", "note-imported", "import", None),
        (
            "web",
            "note-web",
            "用户粘贴文本导入",
            Some("https://example.invalid"),
        ),
    ] {
        connection.execute("INSERT INTO wiki_pages(id,slug,kind,title,content_md,area,first_seen_at,last_seen_at,created_at,updated_at,source_url) VALUES(?1,?2,'note','title','original body','imported','t','t','t','t',?3)",rusqlite::params![id,slug,url]).unwrap();
        connection.execute("INSERT INTO wiki_revisions(id,page_id,content_md,reason,created_at) VALUES(?1,?2,'original body',?3,'t')",rusqlite::params![format!("r-{id}"),id,reason]).unwrap();
    }
    initialize(&mut connection).unwrap();
    let result: (String, String, String, String) = connection
        .query_row(
            "SELECT slug,kind,content_md,human_edited_at FROM wiki_pages WHERE id='manual'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        result,
        (
            "note-legacy".into(),
            "topic".into(),
            "original body".into(),
            "t".into()
        )
    );
    let protected: i64 = connection
        .query_row(
            "SELECT count(*) FROM wiki_pages WHERE id IN ('imported','web') AND kind='note'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(protected, 2);
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM wiki_revisions", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        3
    );
}

#[test]
fn semantic_compass_upgrades_v79_and_retires_unverified_keyword_cards() {
    let mut connection = Connection::open_in_memory().unwrap();
    migrations()
        .unwrap()
        .to_version(&mut connection, 79)
        .unwrap();
    insert(&connection, "legacy-compass", "near", "active");
    connection.execute("INSERT INTO goal_compass_nudges(id,goal_id,goal_content,current_focus,stalled_days,recent_topics,status,created_at) VALUES('old','legacy-compass','goal','focus',4,'topics','pending','2026-11-08T00:00:00Z')",[]).unwrap();
    initialize(&mut connection).unwrap();
    let (status, assessment): (String, Option<String>) = connection
        .query_row(
            "SELECT status,assessment_id FROM goal_compass_nudges WHERE id='old'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(status, "realigned");
    assert!(assessment.is_none());
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM goal_compass_assessments", [], |r| r
                .get::<_, i64>(
                0
            ))
            .unwrap(),
        0
    );
}

#[test]
fn memory_content_migration_preserves_independent_text_and_missing_pages() {
    let mut c = Connection::open_in_memory().unwrap();
    initialize_test_version(&mut c, 94).unwrap();
    c.execute_batch("INSERT INTO wiki_pages(id,slug,kind,title,content_md,first_seen_at,last_seen_at,created_at,updated_at) VALUES('page','saved','topic','title','original','t','t','t','t');
    INSERT INTO personal_memory_claims(id,page_slug,body_hash,kind,subject,predicate,conversation_id,basis_json,updated_at,review_after,content) VALUES('old','saved','hash','semantic','user','old','owner','[]','t','t',NULL),('direct','saved','hash','semantic','user','direct','owner','[]','t','t','independent'),('missing','gone','hash','semantic','user','missing','owner','[]','t','t',NULL);").unwrap();
    initialize(&mut c).unwrap();
    initialize(&mut c).unwrap();
    let read = |id| {
        c.query_row(
            "SELECT content FROM personal_memory_claims WHERE id=?1",
            [id],
            |r| r.get::<_, Option<String>>(0),
        )
        .unwrap()
    };
    assert_eq!(read("old").as_deref(), Some("original"));
    assert_eq!(read("direct").as_deref(), Some("independent"));
    assert_eq!(read("missing"), None);
}

#[test]
fn v103_preserves_inflight_recovery_bytes_and_removes_parallel_request_state() {
    let mut connection = Connection::open_in_memory().unwrap();
    initialize_test_version(&mut connection, 102).unwrap();
    connection.execute("INSERT INTO sync_snapshot_exports(id,recipient_device_id,key_version,state,transport,cached_manifest) VALUES('inflight','peer',1,'building','blob',x'CAFE')",[]).unwrap();
    connection.execute("INSERT INTO sync_snapshot_export_chunks(snapshot_id,chunk_index,encrypted_envelope) VALUES('inflight',0,x'BEEF')",[]).unwrap();
    connection.execute("INSERT INTO sync_resnapshot_requests(device_id,snapshot_id,request_nonce,open) VALUES('peer','inflight',7,1)",[]).unwrap();
    initialize(&mut connection).unwrap();
    let data:(bool,Vec<u8>)=connection.query_row("SELECT recovery_pending,cached_manifest FROM sync_snapshot_exports WHERE id='inflight'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(data, (true, vec![0xCA, 0xFE]));
    assert_eq!(
        connection
            .query_row(
                "SELECT encrypted_envelope FROM sync_snapshot_export_chunks",
                [],
                |r| r.get::<_, Vec<u8>>(0)
            )
            .unwrap(),
        vec![0xBE, 0xEF]
    );
    assert!(
        connection
            .prepare("SELECT * FROM sync_resnapshot_requests")
            .is_err()
    );
}

#[test]
fn v108_preserves_explicit_legacy_withdrawals_and_replaces_snapshot_grants() {
    let mut db = Connection::open_in_memory().unwrap();
    initialize_test_version(&mut db, 107).unwrap();
    for (source, enabled, expires) in [
        ("revoked", false, None),
        ("limited", true, Some("2099-01-01T00:00:00Z")),
        ("open", true, None),
    ] {
        db.execute("INSERT INTO personal_memory_grants(source_id,target_id,message_bound,source_hash,enabled,expires_at) VALUES(?1,'target',10,'h',?2,?3)",rusqlite::params![source,enabled,expires]).unwrap();
    }
    initialize(&mut db).unwrap();
    let sources: Vec<String> = db
        .prepare("SELECT source_id FROM conversation_history_exclusions ORDER BY source_id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(sources, vec!["limited", "revoked"]);
    assert!(db.prepare("SELECT * FROM personal_memory_grants").is_err());
}

#[test]
fn early_v108_missing_exclusion_enabled_preserves_restrictions_and_versions() {
    for version in [108, 110] {
        let mut db = Connection::open_in_memory().unwrap();
        initialize_test_version(&mut db, version).unwrap();
        db.execute_batch(
            "ALTER TABLE conversation_history_exclusions DROP COLUMN enabled;
             INSERT INTO conversation_history_exclusions(source_id,target_id,version) VALUES('source','*',7);",
        )
        .unwrap();
        initialize(&mut db).unwrap();
        let restriction: (bool, i64) = db
            .query_row(
                "SELECT enabled,version FROM conversation_history_exclusions WHERE source_id='source' AND target_id='*'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(restriction, (true, 7));
        db.execute(
            "UPDATE conversation_history_exclusions SET enabled=0,version=8",
            [],
        )
        .unwrap();
        initialize(&mut db).unwrap();
        let row: (String, String, bool, i64) = db
            .query_row(
                "SELECT source_id,target_id,enabled,version FROM conversation_history_exclusions",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(row, ("source".into(), "*".into(), false, 8));
    }
}

#[test]
fn early_v109_missing_translation_glossary_preserves_cached_content() {
    for version in [109, 110] {
        let mut db = Connection::open_in_memory().unwrap();
        initialize_test_version(&mut db, version).unwrap();
        db.execute_batch(
            "ALTER TABLE translation_artifacts DROP COLUMN glossary_json;
             INSERT INTO translation_artifacts(id,source_text,target_locale,contract_version,translated_text)
             VALUES('cached','original','en',3,'translation');",
        ).unwrap();
        initialize(&mut db).unwrap();
        let cached: (String, String) = db
            .query_row(
                "SELECT translated_text,glossary_json FROM translation_artifacts WHERE id='cached'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(cached, ("translation".into(), "[]".into()));
        db.execute("UPDATE translation_artifacts SET glossary_json='[{\"source\":\"original\"}]' WHERE id='cached'", []).unwrap();
        initialize(&mut db).unwrap();
        let glossary: String = db
            .query_row(
                "SELECT glossary_json FROM translation_artifacts WHERE id='cached'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(glossary, "[{\"source\":\"original\"}]");
    }
}

#[test]
fn early_v111_missing_compaction_accounting_preserves_attempts_and_usage() {
    for keep_owner in [false, true] {
        let mut db = memory_db();
        db.execute_batch(
            "INSERT INTO conversations(id,title,created_at,updated_at)
             VALUES('conversation','test','t','t');
             INSERT INTO chat_compaction_attempts(basis,conversation_id,status,retry_after,owner,provider_basis,physical_requests,reserved_tokens,prompt_tokens,completion_tokens,cached_tokens,updated_at)
             VALUES('basis','conversation','running','future','worker','provider',3,500,300,100,50,'t');
             ALTER TABLE chat_compaction_attempts DROP COLUMN provider_basis;
             ALTER TABLE chat_compaction_attempts DROP COLUMN physical_requests;
             ALTER TABLE chat_compaction_attempts DROP COLUMN reserved_tokens;
             ALTER TABLE chat_compaction_attempts DROP COLUMN prompt_tokens;
             ALTER TABLE chat_compaction_attempts DROP COLUMN completion_tokens;
             ALTER TABLE chat_compaction_attempts DROP COLUMN cached_tokens;",
        ).unwrap();
        if !keep_owner {
            db.execute_batch("ALTER TABLE chat_compaction_attempts DROP COLUMN owner;")
                .unwrap();
        }
        initialize(&mut db).unwrap();
        let attempt: (String, String, String, Option<String>, Option<String>, i64, i64, Option<i64>, Option<i64>, Option<i64>) = db.query_row(
            "SELECT conversation_id,status,retry_after,owner,provider_basis,physical_requests,reserved_tokens,prompt_tokens,completion_tokens,cached_tokens FROM chat_compaction_attempts WHERE basis='basis'",
            [],
            |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?,row.get(6)?,row.get(7)?,row.get(8)?,row.get(9)?)),
        ).unwrap();
        assert_eq!(
            attempt,
            (
                "conversation".into(),
                "running".into(),
                "future".into(),
                keep_owner.then(|| "worker".into()),
                None,
                0,
                0,
                None,
                None,
                None
            )
        );
        db.execute_batch(
            "UPDATE chat_compaction_attempts SET owner='worker',provider_basis='provider',physical_requests=3,reserved_tokens=500,prompt_tokens=300,completion_tokens=100,cached_tokens=50;",
        ).unwrap();
        initialize(&mut db).unwrap();
        let usage: (String, String, i64, i64, i64, i64, i64) = db.query_row(
            "SELECT owner,provider_basis,physical_requests,reserved_tokens,prompt_tokens,completion_tokens,cached_tokens FROM chat_compaction_attempts WHERE basis='basis'",
            [],
            |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?,row.get(6)?)),
        ).unwrap();
        assert_eq!(
            usage,
            ("worker".into(), "provider".into(), 3, 500, 300, 100, 50)
        );
        let requests: i64 = db.query_row(
            "SELECT COALESCE(SUM(physical_requests),0) FROM chat_compaction_attempts WHERE conversation_id=?1 AND updated_at>?2",
            ["conversation", ""],
            |row| row.get(0),
        ).unwrap();
        assert_eq!(requests, 3);
    }
}

#[test]
fn early_context_schemas_upgrade_all_generation_dependencies_without_resetting_data() {
    let fresh = memory_db();
    let objects = |db: &Connection| -> Vec<(String, String)> {
        db.prepare("SELECT name,type FROM sqlite_master WHERE tbl_name IN ('context_budget_settings','ai_provider_capabilities','ai_request_diagnostics','ai_request_attempts') ORDER BY name")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    for version in [110, 111, 112] {
        let mut db = Connection::open_in_memory().unwrap();
        initialize_test_version(&mut db, version).unwrap();
        if version >= 111 {
            db.execute_batch(
                "DROP TABLE ai_provider_capabilities;
                 DROP TABLE context_budget_settings;
                 DROP TABLE ai_request_attempts;
                 DROP TABLE ai_request_diagnostics;
                 ALTER TABLE conversation_page_marks DROP COLUMN revoked;
                 ALTER TABLE chat_summary_nodes DROP COLUMN protected_json;
                 ALTER TABLE chat_compaction_attempts DROP COLUMN metrics_json;",
            )
            .unwrap();
        }
        initialize(&mut db).unwrap();
        assert_eq!(objects(&db), objects(&fresh));
        for (table, column) in [
            ("conversation_page_marks", "revoked"),
            ("chat_summary_nodes", "protected_json"),
            ("chat_compaction_attempts", "metrics_json"),
        ] {
            let present: bool = db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
                    [table, column],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(present, "v{version}: {table}.{column}");
        }
        db.execute_batch(
            "UPDATE context_budget_settings SET trigger_percent=70,history_target=8000;
             INSERT INTO ai_request_diagnostics(id,execution_id,provider_id,model,status,started_at,lease_until)
             VALUES('request','execution','provider','model','running',1,2);
             INSERT INTO ai_request_attempts(request_id,attempt,trigger,budget_json,status)
             VALUES('request',1,'initial','{}','running');",
        ).unwrap();
        initialize(&mut db).unwrap();
        let settings: (i64, i64) = db.query_row(
            "SELECT trigger_percent,history_target FROM context_budget_settings WHERE singleton=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).unwrap();
        assert_eq!(settings, (70, 8000));
        let attempts: i64 = db
            .query_row("SELECT COUNT(*) FROM ai_request_attempts", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(attempts, 1);
        let capabilities: i64 = db
            .query_row("SELECT COUNT(*) FROM ai_provider_capabilities", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(capabilities, 0);
    }
}
