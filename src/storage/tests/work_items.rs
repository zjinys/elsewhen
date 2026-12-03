use super::*;

#[test]
fn work_item_discussions_separate_references_and_keep_archived_and_deleted_history() {
    let path = temporary_database();
    let store = Store::open(&path).unwrap();
    entity_page(&store, "topic/backup", "topic", "Backup");
    let a = store
        .create_todo("A", "normal", None, None, Some("topic/backup"), None, false)
        .unwrap();
    let b = store
        .create_todo("B", "normal", None, None, Some("topic/backup"), None, false)
        .unwrap();
    assert!(
        store
            .list_wiki_pages(Some("work_item"), None)
            .unwrap()
            .is_empty()
    );
    let pa = store.open_todo_discussion(&a.id).unwrap();
    let pb = store.open_todo_discussion(&b.id).unwrap();
    assert_ne!(pa.id, pb.id);
    assert_eq!(pa.kind, "work_item");
    assert_eq!(store.open_todo_discussion(&a.id).unwrap().id, pa.id);
    assert_eq!(
        store
            .get_todo(&a.id)
            .unwrap()
            .unwrap()
            .related_wiki_slug
            .as_deref(),
        Some("topic/backup")
    );
    assert_eq!(store.list_wiki_pages(None, None).unwrap().len(), 1);
    assert!(!crate::knowledge::participating(&pa));
    assert!(
        crate::knowledge::select::citation_for_page_explicit(&store, &pa, "test".into(), 100)
            .unwrap()
            .is_none()
    );
    assert!(!crate::wiki::validate_digest_kind("work_item"));
    store
        .update_todo_status(&a.id, TodoStatus::Archived)
        .unwrap();
    assert_eq!(
        store.todo_for_discussion(&pa.id).unwrap().unwrap().status,
        TodoStatus::Archived
    );
    let old = crate::knowledge::authoring::revision_basis(&store, &pa).unwrap();
    store.update_todo_status(&a.id, TodoStatus::Done).unwrap();
    assert!(crate::knowledge::authoring::compare_revision_basis(&store, &pa, Some(&old)).is_err());
    store.delete_todo(&a.id).unwrap();
    assert!(store.get_wiki_page(&pa.slug).unwrap().is_some());
    assert!(store.todo_for_discussion(&pa.id).unwrap().is_none());
}

#[test]
fn work_item_results_are_atomic_idempotent_and_retain_original_context() {
    let path = temporary_database();
    let store = Store::open(&path).unwrap();
    let a = store
        .create_todo("Backup", "normal", None, None, None, None, false)
        .unwrap();
    let b = store
        .create_todo("Other", "normal", None, None, None, None, false)
        .unwrap();
    let id = store
        .record_todo_result(&a.id, "Restore test passed", "result-1", None)
        .unwrap();
    assert_eq!(
        store
            .record_todo_result(&a.id, "Restore test passed", "result-1", None)
            .unwrap(),
        id
    );
    assert!(
        store
            .record_todo_result(&b.id, "Restore test passed", "result-1", None)
            .is_err()
    );
    assert!(
        store
            .record_todo_result(&a.id, "Changed text", "result-1", None)
            .is_err()
    );
    assert_eq!(store.list_events().unwrap().len(), 1);
    assert!(
        store
            .get_todo(&a.id)
            .unwrap()
            .unwrap()
            .discussion_page_id
            .is_none()
    );
    assert_eq!(
        store.get_todo(&a.id).unwrap().unwrap().status,
        TodoStatus::Open
    );
    let jobs: i64 = store
        .connection
        .query_row(
            "SELECT count(*) FROM knowledge_digest_jobs WHERE event_id=?1",
            [&id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(jobs, 1);
    store.update_todo_status(&a.id, TodoStatus::Done).unwrap();
    let results = store.todo_results(&a.id).unwrap();
    assert_eq!(results["results"][0]["context"]["status"], "open");
    assert_eq!(results["results"][0]["text"], "Restore test passed");
    store.delete_todo(&a.id).unwrap();
    assert_eq!(
        store.todo_results(&a.id).unwrap()["results"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store
            .record_todo_result(&a.id, "Restore test passed", "result-1", None)
            .unwrap(),
        id
    );
}

#[test]
fn work_item_correction_keeps_history_and_invalidates_direct_and_transitive_evidence() {
    let path = temporary_database();
    let store = Store::open(&path).unwrap();
    let todo = store
        .create_todo("Backup", "normal", None, None, None, None, false)
        .unwrap();
    let other = store
        .create_todo("Other", "normal", None, None, None, None, false)
        .unwrap();
    let event = store
        .record_todo_result(&todo.id, "Restore passed", "correction-original", None)
        .unwrap();
    let mut draft = wiki_draft("method/restore", "method", "Restore passed");
    draft.source_event_ids = vec![event.clone()];
    let original = store
        .upsert_wiki_page(&draft, ContentPolicy::Always)
        .unwrap()
        .page;
    let derivative = store
        .create_derivative(
            &original.slug,
            "summary",
            "Summary",
            "Restore passed",
            "test",
        )
        .unwrap();
    assert!(
        crate::knowledge::citation_for_page(&store, &original, "test".into(), 80)
            .unwrap()
            .is_some()
    );
    assert!(
        store
            .record_todo_result(&other.id, "Failed", "wrong-task", Some(&event))
            .is_err()
    );
    let correction = store
        .record_todo_result(
            &todo.id,
            "Restore actually failed",
            "correction-new",
            Some(&event),
        )
        .unwrap();
    assert_ne!(event, correction);
    assert_eq!(store.list_events().unwrap().len(), 2);
    assert!(!store.recordable_event(&event).unwrap());
    assert!(
        crate::knowledge::citation_for_page(&store, &original, "test".into(), 80)
            .unwrap()
            .is_none()
    );
    assert!(crate::knowledge::dependencies::stale(&store, &derivative.id).unwrap());
    assert!(
        store
            .record_todo_result(
                &todo.id,
                "Another correction",
                "correction-late",
                Some(&event)
            )
            .is_err()
    );
    assert_eq!(
        store
            .record_todo_result(
                &todo.id,
                "Restore actually failed",
                "correction-new",
                Some(&event)
            )
            .unwrap(),
        correction
    );
    assert!(
        store
            .record_todo_result(&todo.id, "Restore actually failed", "correction-new", None)
            .is_err()
    );
    let results = store.todo_results(&todo.id).unwrap();
    assert!(
        results["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["event_id"] == event && r["corrected"] == true)
    );
}

#[test]
fn work_item_atomic_failures_leave_no_partial_page_or_event() {
    let path = temporary_database();
    let store = Store::open(&path).unwrap();
    let todo = store
        .create_todo("Backup", "normal", None, None, None, None, false)
        .unwrap();
    store.connection.execute_batch("CREATE TRIGGER fail_task_link BEFORE UPDATE OF discussion_page_id ON todos BEGIN SELECT RAISE(ABORT,'injected'); END;").unwrap();
    assert!(store.open_todo_discussion(&todo.id).is_err());
    assert!(
        store
            .list_wiki_pages(Some("work_item"), None)
            .unwrap()
            .is_empty()
    );
    store.connection.execute_batch("CREATE TRIGGER fail_result_job BEFORE INSERT ON knowledge_digest_jobs BEGIN SELECT RAISE(ABORT,'injected'); END;").unwrap();
    assert!(
        store
            .record_todo_result(&todo.id, "Restore passed", "fail-key", None)
            .is_err()
    );
    assert!(store.list_events().unwrap().is_empty());
    let count: i64 = store
        .connection
        .query_row("SELECT count(*) FROM input_records", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn work_item_wire_rejects_missing_relation_field_instead_of_clearing_it() {
    let path = temporary_database();
    let store = Store::open(&path).unwrap();
    let todo = store
        .create_todo("Backup", "normal", None, None, None, None, false)
        .unwrap();
    let value = serde_json::json!({"id":todo.id,"title":todo.title,"status":"open","priority":"normal","due_at":null,"reminder":false,"related_event_id":null,"related_wiki_slug":null,"note":null,"created_at":todo.created_at,"updated_at":todo.updated_at});
    assert!(serde_json::from_value::<crate::sync::protocol::TodoRecord>(value.clone()).is_err());
    let mut value = value;
    value["discussion_page_id"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<crate::sync::protocol::TodoRecord>(value).is_ok());
}

#[test]
fn work_item_legacy_adoption_keeps_identity_and_shared_markers_require_review() {
    let path = temporary_database();
    let store = Store::open(&path).unwrap();
    let todo = store
        .create_todo("Backup", "normal", None, None, None, None, false)
        .unwrap();
    let mut draft = wiki_draft("topic/old-task", "topic", "# Backup\n\nOld status: open");
    draft.tags = vec!["work-item".into(), format!("work-item-id:{}", todo.id)];
    let old = store
        .upsert_wiki_page(&draft, ContentPolicy::Always)
        .unwrap()
        .page;
    let conversation = store
        .create_wiki_chat_conversation(&old.slug, "old discussion")
        .unwrap();
    store
        .set_todo_related_wiki_slug(&todo.id, &old.slug)
        .unwrap();
    let adopted = store.open_todo_discussion(&todo.id).unwrap();
    assert_eq!(adopted.id, old.id);
    assert_eq!(adopted.content_md, old.content_md);
    assert_eq!(
        store
            .find_wiki_chat_conversation(&old.slug)
            .unwrap()
            .unwrap(),
        conversation
    );
    assert!(
        store
            .get_todo(&todo.id)
            .unwrap()
            .unwrap()
            .related_wiki_slug
            .is_none()
    );
    assert_eq!(adopted.kind, "work_item");
    let a = store
        .create_todo("A", "normal", None, None, None, None, false)
        .unwrap();
    let mut d = wiki_draft("topic/shared-old", "topic", "Old discussion");
    d.tags = vec![format!("work-item-id:{}", a.id)];
    let page = store
        .upsert_wiki_page(&d, ContentPolicy::Always)
        .unwrap()
        .page;
    store.set_todo_related_wiki_slug(&a.id, &page.slug).unwrap();
    store
        .create_todo("B", "normal", None, None, Some(&page.slug), None, false)
        .unwrap();
    assert!(store.open_todo_discussion(&a.id).is_err());
    assert_eq!(
        store.get_wiki_page(&page.slug).unwrap().unwrap().kind,
        "topic"
    );
}
