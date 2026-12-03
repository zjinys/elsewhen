use super::*;

#[test]
fn narrative_memory_sync_preserves_manual_edits_and_forgetting() {
    let first = Database::new("a");
    let second = Database::new("b");
    pair(&first, &second);
    let document = first.store.edit_narrative("empty", "我偏好简洁直接的回答。").unwrap();
    deliver(&first, &second);
    assert_eq!(second.store.narrative_visible().unwrap(), document);
    first.store.forget_narrative(&document.revision, &document.paragraphs[0].id).unwrap();
    deliver(&first, &second);
    let current = second.store.narrative_visible().unwrap();
    assert!(current.paragraphs.is_empty());
    assert_eq!(current.forgotten.len(), 1);
}

#[test]
fn concurrent_narrative_edits_use_existing_conflict_protection() {
    let first = Database::new("a");
    let second = Database::new("b");
    pair(&first, &second);
    let document = first.store.edit_narrative("empty", "原始人工内容").unwrap();
    deliver(&first, &second);
    first.store.edit_narrative(&document.revision, "第一端修改").unwrap();
    second.store.edit_narrative(&document.revision, "第二端修改").unwrap();
    deliver(&first, &second);
    assert_eq!(second.store.narrative_visible().unwrap().text(), "第二端修改");
    let conflicts = second.store.list_object_conflicts().unwrap();
    assert_eq!(conflicts.len(),1);
    assert_eq!(conflicts[0].object_id, "document:personal");
}

fn seed(store: &Store) {
    let body = "I prefer short answers";
    let hash = crate::storage::knowledge::content_hash(body);
    store.connection.execute("INSERT INTO personal_memory_claims(id,page_slug,body_hash,kind,subject,predicate,state,scope,conversation_id,confirmed_hash,basis_json,updated_at,review_after,content) VALUES('memory-one','',?1,'semantic','user','style','active','personal','conversation',?1,'[]','t1','t1',?2)",params![hash,body]).unwrap();
}
#[test]
fn memory_offline_conflict_review_and_tombstone_do_not_resurrect() {
    let a = Database::new("a");
    let b = Database::new("b");
    pair(&a, &b);
    seed(&a.store);
    deliver(&a, &b);
    assert_eq!(b.count("personal_memory_claims"), 1);
    a.store
        .connection
        .execute(
            "UPDATE personal_memory_claims SET excluded=1,version=version+1 WHERE id='memory-one'",
            [],
        )
        .unwrap();
    b.store
        .connection
        .execute(
            "UPDATE personal_memory_claims SET pinned=1,version=version+1 WHERE id='memory-one'",
            [],
        )
        .unwrap();
    deliver(&a, &b);
    let reviews = b.store.list_object_conflicts().unwrap();
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0].object_kind, "personal_memory");
    assert_eq!(
        b.store.memory_claim("memory-one").unwrap().unwrap().pinned,
        true
    );
    b.store
        .resolve_object_conflict(
            &reviews[0].op_id,
            reviews[0].local_updated_at.as_deref(),
            true,
        )
        .unwrap();
    assert!(
        b.store
            .memory_claim("memory-one")
            .unwrap()
            .unwrap()
            .excluded
    );
    let resolved = b.store.memory_claim("memory-one").unwrap().unwrap();
    let published = b.store.pending_sync_operations("a", 100).unwrap();
    let last = published
        .iter()
        .rev()
        .find_map(|op| match &op.mutation {
            crate::sync::protocol::SyncMutation::PersonalMemoryChanged { document, .. } => {
                Some(serde_json::from_str::<serde_json::Value>(document).unwrap())
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(last["claim"]["version"], resolved.version);
    deliver(&b, &a);
    for review in a.store.list_object_conflicts().unwrap() {
        a.store
            .resolve_object_conflict(&review.op_id, review.local_updated_at.as_deref(), true)
            .unwrap();
    }
    let c = Database::new("c");
    let d = Database::new("d");
    pair(&c, &d);
    seed(&c.store);
    let old = deliver(&c, &d);
    c.store.connection.execute("UPDATE personal_memory_claims SET state='deleted',content=NULL,version=version+1 WHERE id='memory-one'",[]).unwrap();
    deliver(&c, &d);
    for op in old {
        d.store
            .receive_sync_operation("c", &serde_json::to_vec(&op).unwrap())
            .unwrap();
    }
    let removed = d.store.memory_claim("memory-one").unwrap().unwrap();
    assert_eq!(removed.state, "deleted");
    assert!(removed.content.is_none());
}
#[test]
fn completed_translation_reused_remotely_without_leases_or_response_logs() {
    let a = Database::new("a");
    let b = Database::new("b");
    pair(&a, &b);
    let id = hash(&serde_json::to_vec(&(1, "zh-Hans", "Hello world")).unwrap());
    a.store.connection.execute("INSERT INTO translation_artifacts(id,source_text,target_locale,contract_version,translated_text,lease_owner,lease_until) VALUES(?1,'Hello world','zh-Hans',1,'你好世界','private-lease',9999999999)",[&id]).unwrap();
    deliver(&a, &b);
    deliver(&a, &b);
    let r: (String, Option<String>) = b
        .store
        .connection
        .query_row(
            "SELECT translated_text,lease_owner FROM translation_artifacts WHERE id=?1",
            [&id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(r, ("你好世界".into(), None));
    assert_eq!(b.count("translation_attempts"), 0);
    assert_eq!(b.count("translation_sync_dirty"), 0);
    assert_eq!(a.store.pending_sync_operations("b", 100).unwrap().len(), 1);
}
#[test]
fn policy_is_synchronized_but_access_exclusions_are_local() {
    let a = Database::new("a");
    let b = Database::new("b");
    pair(&a, &b);
    a.store
        .connection
        .execute(
            "INSERT INTO personal_memory_policy VALUES('blocked:semantic','true')",
            [],
        )
        .unwrap();
    a.store.connection.execute("INSERT INTO conversation_history_exclusions(source_id,target_id,enabled) VALUES('source','*',1)",[]).unwrap();
    deliver(&a, &b);
    assert_eq!(
        b.store
            .memory_policy("blocked:semantic")
            .unwrap()
            .as_deref(),
        Some("true")
    );
    assert_eq!(b.count("conversation_history_exclusions"), 0);
}

#[test]
fn claim_decisions_and_goal_links_travel_atomically_and_reject_stale_review() {
    let a = Database::new("a");
    let b = Database::new("b");
    pair(&a, &b);
    seed(&a.store);
    let goal = a
        .store
        .create_goal("Use concise responses", crate::storage::GoalPhase::Near)
        .unwrap();
    a.store.connection.execute("INSERT INTO personal_memory_goal_links(claim_id,goal_id,reason,created_at) VALUES('memory-one',?1,'User linked goal','t')",[&goal.id]).unwrap();
    a.store.connection.execute("INSERT INTO personal_memory_decisions(id,claim_id,conversation_id,operation,expected_version,args_json,created_at) VALUES('decision','memory-one','conversation','confirm',1,'{}','t')",[]).unwrap();
    deliver(&a, &b);
    assert_eq!(b.count("personal_memory_goal_links"), 1);
    assert_eq!(b.count("personal_memory_decisions"), 1);
    let initial = b.store.memory_claim("memory-one").unwrap().unwrap().version;
    a.store
        .connection
        .execute(
            "UPDATE personal_memory_claims SET excluded=1,version=version+1 WHERE id='memory-one'",
            [],
        )
        .unwrap();
    deliver(&a, &b);
    assert!(b.store.memory_claim("memory-one").unwrap().unwrap().version > initial);
    assert_eq!(b.count("memory_sync_dirty"), 0);
}
#[test]
fn remote_memory_is_usable_only_with_its_recorded_source() {
    let a = Database::new("a");
    let b = Database::new("b");
    pair(&a, &b);
    let conv = a
        .store
        .create_conversation(Some("Preference"), None)
        .unwrap();
    a.store
        .submit_conversation_input(&conv, "I prefer short answers", None)
        .unwrap();
    let message: String = a
        .store
        .connection
        .query_row(
            "SELECT id FROM messages WHERE conversation_id=?1 AND role='user'",
            [&conv],
            |r| r.get(0),
        )
        .unwrap();
    seed(&a.store);
    let source = crate::storage::knowledge::content_hash("I prefer short answers");
    let basis = serde_json::json!([{"kind":"message","id":message,"version":source,"quote":"short answers","offset":9,"independent_group":null}]);
    a.store.connection.execute("UPDATE personal_memory_claims SET conversation_id=?1,basis_json=?2 WHERE id='memory-one'",params![conv,basis.to_string()]).unwrap();
    deliver(&a, &b);
    let claim = b.store.memory_claim("memory-one").unwrap().unwrap();
    assert_eq!(b.store.memory_validity(&claim).unwrap(), "current");
    b.store
        .connection
        .execute("UPDATE conversations SET archived=1 WHERE id=?1", [conv])
        .unwrap();
    assert_ne!(b.store.memory_validity(&claim).unwrap(), "current");
}

#[test]
fn completed_remote_translation_wins_an_active_local_lease_and_cannot_be_replaced() {
    let a = Database::new("a");
    let b = Database::new("b");
    pair(&a, &b);
    let id = hash(&serde_json::to_vec(&(2, "en", "原文")).unwrap());
    b.store.connection.execute("INSERT INTO translation_artifacts(id,source_text,target_locale,contract_version,lease_owner,lease_until) VALUES(?1,'原文','en',2,'running',unixepoch()+300)",[&id]).unwrap();
    a.store.connection.execute("INSERT INTO translation_artifacts(id,source_text,target_locale,contract_version,translated_text) VALUES(?1,'原文','en',2,'Original')",[&id]).unwrap();
    deliver(&a, &b);
    let changed=b.store.connection.execute("UPDATE translation_artifacts SET translated_text='Late' WHERE id=?1 AND lease_owner='running' AND translated_text IS NULL",[&id]).unwrap();
    assert_eq!(changed, 0);
    assert_eq!(
        b.store
            .connection
            .query_row(
                "SELECT translated_text FROM translation_artifacts WHERE id=?1",
                [&id],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "Original"
    );
}

#[test]
fn terminology_context_is_part_of_the_synchronized_artifact_identity() {
    let a = Database::new("a");
    let b = Database::new("b");
    pair(&a, &b);
    let glossary = r#"[{"source":"license","target":"许可"}]"#;
    let id = hash(&serde_json::to_vec(&(3, "zh-Hans", "license details", glossary)).unwrap());
    a.store.connection.execute("INSERT INTO translation_artifacts(id,source_text,target_locale,contract_version,translated_text,glossary_json) VALUES(?1,'license details','zh-Hans',3,'许可详情',?2)",params![id,glossary]).unwrap();
    deliver(&a, &b);
    assert_eq!(
        b.store
            .connection
            .query_row(
                "SELECT glossary_json FROM translation_artifacts WHERE id=?1",
                [&id],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        glossary
    );
}
