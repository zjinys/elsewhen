use super::*;

#[test]
fn signed_inactive_members_preserve_revocation_and_allow_active_members_to_progress() {
    let a = Db::owner();
    let b = Db::new("b");
    enroll(&a, &b);
    let mut roster = a.store.current_signed_roster().unwrap().unwrap().roster;
    roster.revision += 1;
    roster
        .members
        .iter_mut()
        .find(|member| member.device.device_id == "b")
        .unwrap()
        .active = false;
    let signed = SignedRoster::sign(roster, &a.signer).unwrap();
    a.store
        .apply_signed_roster(&signed.encode().unwrap())
        .unwrap();
    b.store
        .apply_signed_roster(&signed.encode().unwrap())
        .unwrap();
    assert!(a.store.background_processing_allowed().unwrap());
    assert!(!a.active("b"));
    assert!(!b.store.local_sync_membership_active().unwrap());
    assert!(
        a.store
            .require_sync_transport_key("b", &b.signer.public_key(), false)
            .is_err()
    );
    let c = Db::new("c");
    enroll(&a, &c);
    assert!(!c.active("b"));
    assert!(c.active("a"));
    let mut revived = a.store.current_signed_roster().unwrap().unwrap().roster;
    revived.revision += 1;
    let mut retired = signed
        .roster
        .members
        .iter()
        .find(|member| member.device.device_id == "b")
        .unwrap()
        .clone();
    retired.active = true;
    revived.members.push(retired);
    revived
        .members
        .sort_by(|left, right| left.device.device_id.cmp(&right.device.device_id));
    let revived = SignedRoster::sign(revived, &a.signer).unwrap();
    assert!(
        a.store
            .apply_signed_roster(&revived.encode().unwrap())
            .is_err()
    );
}

#[test]
fn signed_roster_cannot_assign_processing_to_a_member() {
    let a = Db::owner();
    let b = Db::new("b");
    enroll(&a, &b);
    let mut roster = a.store.current_signed_roster().unwrap().unwrap().roster;
    roster.processor_device_id = "b".into();
    roster.revision += 1;
    assert_eq!(
        SignedRoster::sign(roster, &a.signer)
            .unwrap_err()
            .to_string(),
        "sync_processor_must_be_owner"
    );
    assert!(a.store.background_processing_allowed().unwrap());
    assert!(!b.store.background_processing_allowed().unwrap());
}

#[test]
fn owner_processing_survives_enrollment_revocation_and_member_local_writes() {
    let a = Db::owner();
    let b = Db::new("b");
    enroll(&a, &b);
    b.store
        .submit_input_as_event("phone offline capture", "capture", None)
        .unwrap();
    assert!(b.store.claim_analysis_job().unwrap().is_none());
    // A local processor-id edit cannot bypass the independently pinned owner.
    b.store
        .connection
        .execute("UPDATE sync_replica SET processor_device_id='b'", [])
        .unwrap();
    assert!(!b.store.background_processing_allowed().unwrap());
    let revision = a.store.sync_roster_anchor().unwrap().revision;
    a.store
        .revoke_signed_sync_member(revision, "b", &a.signer)
        .unwrap();
    assert!(a.store.background_processing_allowed().unwrap());
    let removed:i64=a.store.connection.query_row("SELECT count(*) FROM sqlite_master WHERE type='table' AND name IN ('sync_processor_state','sync_processor_handoffs')",[],|r|r.get(0)).unwrap();
    assert_eq!(removed, 0);
}

#[test]
fn roster_stays_active_only_and_historical_proof_cannot_restore_permissions() {
    let a = Db::owner();
    let b = Db::new("b");
    let (_, _, old) = enroll(&a, &b);
    let revoked = a
        .store
        .revoke_signed_sync_member(2, "b", &a.signer)
        .unwrap();
    assert_eq!(revoked.roster.members.len(), 1);
    let c = Db::new("c");
    enroll(&a, &c);
    assert_eq!(
        c.store
            .current_signed_roster()
            .unwrap()
            .unwrap()
            .roster
            .members
            .len(),
        2
    );
    assert!(
        c.store
            .import_snapshot_source_proof(
                "b",
                "wrong-stream",
                Some(std::str::from_utf8(&old.encode().unwrap()).unwrap())
            )
            .is_err()
    );
    let proof = String::from_utf8(old.encode().unwrap()).unwrap();
    c.store
        .import_snapshot_source_proof("b", "stream-b", Some(&proof))
        .unwrap();
    assert!(!c.active("b"));
    assert!(c.store.signed_snapshot_member("b", "stream-b").unwrap());
    assert!(
        c.store
            .require_sync_transport_key("b", &b.signer.public_key(), false)
            .is_err()
    );
    let mut revived = c.store.current_signed_roster().unwrap().unwrap().roster;
    revived.revision += 1;
    revived.members.push(
        old.roster
            .members
            .iter()
            .find(|m| m.device.device_id == "b")
            .unwrap()
            .clone(),
    );
    revived
        .members
        .sort_by(|a, b| a.device.device_id.cmp(&b.device.device_id));
    assert!(
        c.store
            .apply_signed_roster(
                &SignedRoster::sign(revived, &a.signer)
                    .unwrap()
                    .encode()
                    .unwrap()
            )
            .is_err()
    );
    // Revoking each replacement leaves the current roster bounded by actual devices.
    a.store
        .revoke_signed_sync_member(4, "c", &a.signer)
        .unwrap();
    for index in 0..3 {
        let member = Db::new(&format!("replacement-{index}"));
        enroll(&a, &member);
        let revision = a.store.sync_roster_anchor().unwrap().revision;
        a.store
            .revoke_signed_sync_member(revision, &member.device.device_id, &a.signer)
            .unwrap();
        assert_eq!(
            a.store
                .current_signed_roster()
                .unwrap()
                .unwrap()
                .roster
                .members
                .len(),
            1
        );
    }
}

#[test]
fn fresh_snapshot_recipient_can_validate_revoked_origin_without_enrolling_it() {
    let a = Db::owner();
    let b = Db::new("b");
    enroll(&a, &b);
    b.store
        .submit_input_as_event("historical phone fact", "capture", None)
        .unwrap();
    let operation = b.store.pending_sync_operations("a", 10).unwrap().remove(0);
    a.store
        .receive_sync_operation("b", &serde_json::to_vec(&operation).unwrap())
        .unwrap();
    a.store
        .revoke_signed_sync_member(2, "b", &a.signer)
        .unwrap();
    let c = Db::new("c");
    let (pair, joining, _) = enroll(&a, &c);
    let mut exporter =
        crate::storage::sync::snapshot::SnapshotExporter::new(&a.store, "c", "historical", 1)
            .unwrap();
    exporter.declare_blob("blob-historical-source");
    c.store.begin_snapshot_import("historical", "a", 1).unwrap();
    let mut index = 0;
    while let Some(chunk) = exporter
        .next_encrypted_chunk(&pair.send_key, &a.signer)
        .unwrap()
    {
        c.store
            .stage_snapshot_chunk(
                "historical",
                index,
                "a",
                1,
                &chunk,
                &joining.receive_key,
                &a.signer.public_key(),
            )
            .unwrap();
        index += 1;
    }
    let manifest = exporter.finish(&pair.send_key, &a.signer).unwrap();
    assert!(
        c.store
            .publish_snapshot(
                "historical",
                "a",
                1,
                &manifest,
                &joining.receive_key,
                &a.signer.public_key()
            )
            .unwrap()
    );
    assert_eq!(
        c.store.list_events().unwrap()[0].raw_text,
        "historical phone fact"
    );
    assert!(!c.active("b"));
    assert_eq!(
        c.store
            .current_signed_roster()
            .unwrap()
            .unwrap()
            .roster
            .members
            .len(),
        2
    );
}

#[test]
fn active_snapshot_recovery_preserves_offline_input_and_restarts_idempotently() {
    let a = Db::owner();
    let b = Db::new("b");
    let (pair, joining, _) = enroll(&a, &b);
    a.store
        .submit_input_as_event("owner current fact", "capture", None)
        .unwrap();
    b.store
        .submit_input_as_event("phone offline fact", "capture", None)
        .unwrap();
    // Snapshot can cover an earlier acknowledged prefix of this same identity.
    let first = b.store.pending_sync_operations("a", 10).unwrap().remove(0);
    a.store
        .receive_sync_operation("b", &serde_json::to_vec(&first).unwrap())
        .unwrap();
    b.store
        .submit_input_as_event("phone unacknowledged tail", "capture", None)
        .unwrap();
    let id = "resnap-active-recovery";
    let mut exporter =
        crate::storage::sync::snapshot::SnapshotExporter::new(&a.store, "b", id, 1).unwrap();
    exporter.declare_blob("blob-active-recovery");
    b.store.begin_snapshot_import(id, "a", 1).unwrap();
    let mut index = 0;
    while let Some(chunk) = exporter
        .next_encrypted_chunk(&pair.send_key, &a.signer)
        .unwrap()
    {
        b.store
            .stage_snapshot_chunk(
                id,
                index,
                "a",
                1,
                &chunk,
                &joining.receive_key,
                &a.signer.public_key(),
            )
            .unwrap();
        index += 1;
    }
    let manifest = exporter.finish(&pair.send_key, &a.signer).unwrap();
    // Write after download started: commit must read the latest tail.
    b.store
        .submit_input_as_event("phone concurrent capture", "capture", None)
        .unwrap();
    b.store.connection.execute_batch("CREATE TRIGGER fail_recovery_commit BEFORE UPDATE OF state ON sync_snapshots WHEN NEW.state='applied' BEGIN SELECT RAISE(ABORT,'test rollback'); END;").unwrap();
    assert!(
        b.store
            .publish_snapshot(
                id,
                "a",
                1,
                &manifest,
                &joining.receive_key,
                &a.signer.public_key()
            )
            .is_err()
    );
    assert_eq!(
        b.store.list_events().unwrap().len(),
        3,
        "failed commit cannot add the owner fact or drop offline facts"
    );
    assert!(b.store.snapshot_import_pending().unwrap());
    b.store
        .connection
        .execute_batch("DROP TRIGGER fail_recovery_commit")
        .unwrap();
    assert!(
        b.store
            .publish_snapshot(
                id,
                "a",
                1,
                &manifest,
                &joining.receive_key,
                &a.signer.public_key()
            )
            .unwrap()
    );
    let events = b.store.list_events().unwrap();
    assert_eq!(events.len(), 4);
    assert!(
        events
            .iter()
            .any(|e| e.raw_text == "phone unacknowledged tail")
    );
    assert!(
        events
            .iter()
            .any(|e| e.raw_text == "phone concurrent capture")
    );
    assert_eq!(
        b.store.pending_sync_operations("a", 100).unwrap().len(),
        3,
        "restoration is not an owner receipt"
    );
    let reopened = Store::open(&b.dir.join("test.db")).unwrap();
    assert!(
        reopened
            .publish_snapshot(
                id,
                "a",
                1,
                &manifest,
                &joining.receive_key,
                &a.signer.public_key()
            )
            .unwrap()
    );
    assert_eq!(reopened.list_events().unwrap().len(), 4);
}

fn recover(
    a: &Db,
    b: &Db,
    pair: &ApprovedPair,
    joining: &ApprovedPair,
    suffix: &str,
) -> Result<()> {
    let id = format!("resnap-{suffix}");
    let mut exporter = crate::storage::sync::snapshot::SnapshotExporter::new(
        &a.store,
        &b.device.device_id,
        &id,
        1,
    )?;
    exporter.declare_blob(&format!("blob-recovery-{suffix}"));
    b.store.begin_snapshot_import(&id, "a", 1)?;
    let mut index = 0;
    while let Some(chunk) = exporter.next_encrypted_chunk(&pair.send_key, &a.signer)? {
        b.store.stage_snapshot_chunk(
            &id,
            index,
            "a",
            1,
            &chunk,
            &joining.receive_key,
            &a.signer.public_key(),
        )?;
        index += 1;
    }
    let manifest = exporter.finish(&pair.send_key, &a.signer)?;
    ensure!(
        b.store.publish_snapshot(
            &id,
            "a",
            1,
            &manifest,
            &joining.receive_key,
            &a.signer.public_key()
        )?,
        "incomplete recovery"
    );
    Ok(())
}

fn send_all(a: &Db, b: &Db) {
    for op in a
        .store
        .pending_sync_operations(&b.device.device_id, 100)
        .unwrap()
    {
        b.store
            .receive_sync_operation(&a.device.device_id, &serde_json::to_vec(&op).unwrap())
            .unwrap();
    }
}

#[test]
fn active_recovery_applies_known_deletion_and_retains_bound_offline_conflict() {
    let a = Db::owner();
    let b = Db::new("b");
    let (pair, joining, _) = enroll(&a, &b);
    let deleted = a
        .store
        .create_todo("delete on owner", "normal", None, None, None, None, false)
        .unwrap();
    let edited = a
        .store
        .create_todo("base", "normal", None, None, None, None, false)
        .unwrap();
    send_all(&a, &b);
    a.store.delete_todo(&deleted.id).unwrap();
    a.store
        .update_todo(&edited.id, "owner edit", None, None, None)
        .unwrap();
    b.store
        .update_todo(&edited.id, "offline edit", None, None, None)
        .unwrap();
    let local = b
        .store
        .pending_sync_operations("a", 100)
        .unwrap()
        .last()
        .unwrap()
        .op_id
        .clone();
    recover(&a, &b, &pair, &joining, "mutable").unwrap();
    let deleted_exists: bool = b
        .store
        .connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM todos WHERE id=?1)",
            [&deleted.id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!deleted_exists);
    let reviews = b.store.list_object_conflicts().unwrap();
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0].op_id, local);
    assert_eq!(reviews[0].incoming.summary, "offline edit");
    assert_eq!(reviews[0].local_summary.as_deref(), Some("owner edit"));
    assert_eq!(
        b.store.pending_sync_operations("a", 100).unwrap().len(),
        1,
        "recovery must not manufacture an owner receipt"
    );
    b.store
        .resolve_object_conflict(&local, reviews[0].local_updated_at.as_deref(), true)
        .unwrap();
    assert!(b.store.list_object_conflicts().unwrap().is_empty());
    let title: String = b
        .store
        .connection
        .query_row("SELECT title FROM todos WHERE id=?1", [&edited.id], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(title, "offline edit");
    send_all(&b, &a);
    let owner_title: String = a
        .store
        .connection
        .query_row("SELECT title FROM todos WHERE id=?1", [&edited.id], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        owner_title, "offline edit",
        "explicit review must converge back to owner"
    );
}

#[test]
fn active_recovery_preserves_confirmed_rules_and_rejects_untracked_changes() {
    let a = Db::owner();
    let b = Db::new("b");
    let (pair, joining, _) = enroll(&a, &b);
    let rule = a
        .store
        .add_rule(
            "confirmed original",
            crate::storage::RuleStatus::Active,
            None,
        )
        .unwrap();
    send_all(&a, &b);
    b.store
        .connection
        .execute(
            "UPDATE rules SET content='local confirmed choice' WHERE id=?1",
            [&rule],
        )
        .unwrap();
    let error = recover(&a, &b, &pair, &joining, "protected-rule").unwrap_err();
    assert!(format!("{error:#}").contains("sync_recovery_protected_rule"));
    let content: String = b
        .store
        .connection
        .query_row("SELECT content FROM rules WHERE id=?1", [&rule], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(content, "local confirmed choice");
    assert!(b.store.snapshot_import_pending().unwrap());
}

#[test]
fn active_recovery_rejects_snapshot_older_than_already_received_foreign_updates() {
    let a = Db::owner();
    let b = Db::new("b");
    let (pair, joining, _) = enroll(&a, &b);
    a.store
        .submit_input_as_event("checkpoint prefix", "capture", None)
        .unwrap();
    send_all(&a, &b);
    let id = "resnap-stale-foreign";
    let mut exporter =
        crate::storage::sync::snapshot::SnapshotExporter::new(&a.store, "b", id, 1).unwrap();
    exporter.declare_blob("blob-recovery-stale-foreign");
    b.store.begin_snapshot_import(id, "a", 1).unwrap();
    let mut index = 0;
    while let Some(chunk) = exporter
        .next_encrypted_chunk(&pair.send_key, &a.signer)
        .unwrap()
    {
        b.store
            .stage_snapshot_chunk(
                id,
                index,
                "a",
                1,
                &chunk,
                &joining.receive_key,
                &a.signer.public_key(),
            )
            .unwrap();
        index += 1;
    }
    let manifest = exporter.finish(&pair.send_key, &a.signer).unwrap();
    a.store
        .submit_input_as_event("newer foreign update", "capture", None)
        .unwrap();
    send_all(&a, &b);
    let error = b
        .store
        .publish_snapshot(
            id,
            "a",
            1,
            &manifest,
            &joining.receive_key,
            &a.signer.public_key(),
        )
        .unwrap_err();
    assert!(format!("{error:#}").contains("sync_recovery_snapshot_stale"));
    assert_eq!(b.store.list_events().unwrap().len(), 2);
    assert!(b.store.snapshot_import_pending().unwrap());
}
