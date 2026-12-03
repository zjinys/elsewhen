//! Recovery uses the durable export: restart, generations, receipt fences and enrollment isolation.

use crate::storage::Store;
use crate::storage::sync::{BeginExport, ReplicaIdentity};
use rusqlite::OptionalExtension;
use uuid::Uuid;

struct Db {
    store: Store,
    dir: std::path::PathBuf,
}

impl Db {
    fn new(device: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("elsewhen-sync-resnap-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("test.db")).unwrap();
        store
            .initialize_sync_replica(&ReplicaIdentity {
                dataset_id: "test-dataset".into(),
                device_id: device.into(),
                stream_id: format!("stream-{device}"),
                processor_device_id: "a".into(),
            })
            .unwrap();
        Self { store, dir }
    }

    fn capture_n(&self, prefix: &str, n: usize) {
        for i in 0..n {
            self.store
                .submit_input_as_event(&format!("{prefix}-{i}"), "capture", None)
                .unwrap();
        }
    }

    fn flag(&self, member: &str) {
        self.store
            .connection
            .execute(
                "INSERT INTO sync_member_state(device_id,confirmed_sequence,needs_resnapshot)
                 VALUES(?1,0,1)
                 ON CONFLICT(device_id) DO UPDATE SET needs_resnapshot=1",
                [member],
            )
            .unwrap();
    }

    fn flagged(&self, member: &str) -> bool {
        self.store
            .connection
            .query_row(
                "SELECT needs_resnapshot FROM sync_member_state WHERE device_id=?1",
                [member],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .unwrap()
            .map(|v| v != 0)
            .unwrap_or(false)
    }

    fn export_state(&self, id: &str) -> Option<String> {
        self.store
            .connection
            .query_row(
                "SELECT state FROM sync_snapshot_exports WHERE id=?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .unwrap()
    }

    fn export_watermark(&self, id: &str) -> i64 {
        self.store
            .connection
            .query_row(
                "SELECT local_watermark FROM sync_snapshot_exports WHERE id=?1",
                [id],
                |r| r.get(0),
            )
            .unwrap()
    }

    fn watermark(&self, member: &str) -> Option<i64> {
        self.store
            .connection
            .query_row(
                "SELECT confirmed_sequence FROM sync_member_state WHERE device_id=?1",
                [member],
                |r| r.get(0),
            )
            .optional()
            .unwrap()
    }

    fn mark_export_ready(&self, id: &str) {
        self.store
            .connection
            .execute(
                "UPDATE sync_snapshot_exports SET state='ready' WHERE id=?1",
                [id],
            )
            .unwrap();
    }

    fn end_wire_hash(&self, export_id: &str) -> String {
        let message_id = format!("snapshot-end:{export_id}");
        self.store
            .connection
            .execute(
                "INSERT INTO sync_wire_outbox(message_id,recipient_device_id,payload_hash,key_version,encrypted_envelope)
                 VALUES(?1,'b','end-hash',1,x'00')
                 ON CONFLICT(message_id,recipient_device_id) DO NOTHING",
                [&message_id],
            )
            .unwrap();
        "end-hash".to_string()
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn pair(a: &Db, b: &Db) {
    a.store
        .authorize_sync_member(&b.device(), &b.stream())
        .unwrap();
    b.store
        .authorize_sync_member(&a.device(), &a.stream())
        .unwrap();
}

impl Db {
    fn device(&self) -> String {
        self.store.sync_identity().unwrap().unwrap().device_id
    }
    fn stream(&self) -> String {
        self.store.sync_identity().unwrap().unwrap().stream_id
    }
}

#[test]
fn recovery_export_is_durable_and_immediately_resumable_without_a_request_table() {
    let a = Db::new("a");
    let b = Db::new("b");
    pair(&a, &b);
    assert!(a.store.claim_sync_resnapshot("b", 1).unwrap().is_none());
    a.capture_n("pre", 7);
    a.flag("b");
    let first = a.store.claim_sync_resnapshot("b", 1).unwrap().unwrap();
    assert_eq!(
        a.export_state(&first.snapshot_id).as_deref(),
        Some("building")
    );
    assert_eq!(a.export_watermark(&first.snapshot_id), 7);
    let reopened = Store::open(&a.store.path).unwrap();
    let resumed = reopened.claim_sync_resnapshot("b", 1).unwrap().unwrap();
    assert_eq!(first.snapshot_id, resumed.snapshot_id);
    let absent: bool = a
        .store
        .connection
        .query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM sqlite_master WHERE name='sync_resnapshot_requests')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(absent);
}

#[test]
fn uncached_source_change_rotates_export_and_old_receipt_cannot_clear_new_recovery() {
    let a = Db::new("a");
    let b = Db::new("b");
    pair(&a, &b);
    a.flag("b");
    let first = a.store.claim_sync_resnapshot("b", 1).unwrap().unwrap();
    a.capture_n("changed", 2);
    let second = a.store.claim_sync_resnapshot("b", 1).unwrap().unwrap();
    assert_ne!(first.snapshot_id, second.snapshot_id);
    assert_eq!(
        a.export_state(&first.snapshot_id).as_deref(),
        Some("aborted")
    );
    a.mark_export_ready(&first.snapshot_id);
    a.store
        .acknowledge_snapshot_export(
            "b",
            &first.snapshot_id,
            &format!("snapshot-end:{}", first.snapshot_id),
            &a.end_wire_hash(&first.snapshot_id),
        )
        .unwrap();
    assert!(a.flagged("b"));
    assert!(
        a.store
            .begin_snapshot_export(&first.snapshot_id, "b", 1)
            .unwrap_err()
            .to_string()
            .contains("recovery_transfer_mismatch")
    );
    a.mark_export_ready(&second.snapshot_id);
    a.store
        .acknowledge_snapshot_export(
            "b",
            &second.snapshot_id,
            &format!("snapshot-end:{}", second.snapshot_id),
            &a.end_wire_hash(&second.snapshot_id),
        )
        .unwrap();
    assert!(!a.flagged("b"));
    assert_eq!(a.watermark("b"), Some(2));
    assert!(matches!(
        a.store
            .begin_snapshot_export("next-enrollment", "b", 1)
            .unwrap(),
        BeginExport::Begun
    ));
}

#[test]
fn recovery_ready_waits_for_receipt_and_state_comes_from_the_export() {
    let a = Db::new("a");
    let b = Db::new("b");
    pair(&a, &b);
    a.flag("b");
    let claim = a.store.claim_sync_resnapshot("b", 1).unwrap().unwrap();
    a.mark_export_ready(&claim.snapshot_id);
    assert!(a.store.claim_sync_resnapshot("b", 1).unwrap().is_none());
    let states = a.store.sync_resnapshot_states().unwrap();
    assert_eq!(states.len(), 1);
    assert_eq!(
        states[0].snapshot_id.as_deref(),
        Some(claim.snapshot_id.as_str())
    );
    assert_eq!(states[0].export_state.as_deref(), Some("ready"));
}

#[test]
fn stalled_uncached_export_is_replaced_and_never_uses_an_old_prefix() {
    let a = Db::new("a");
    let b = Db::new("b");
    pair(&a, &b);
    a.flag("b");
    let first = a.store.claim_sync_resnapshot("b", 1).unwrap().unwrap();
    a.store
        .mark_snapshot_blob_progress(&first.snapshot_id, 3)
        .unwrap();
    a.store
        .connection
        .execute(
            "UPDATE sync_snapshot_exports SET progress_at=1 WHERE id=?1",
            [&first.snapshot_id],
        )
        .unwrap();
    let next = a.store.claim_sync_resnapshot("b", 1).unwrap().unwrap();
    assert_ne!(first.snapshot_id, next.snapshot_id);
    assert_eq!(
        a.export_state(&first.snapshot_id).as_deref(),
        Some("aborted")
    );
    let index: i64 = a
        .store
        .connection
        .query_row(
            "SELECT blob_index FROM sync_snapshot_exports WHERE id=?1",
            [&next.snapshot_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(index, 0);
}

#[test]
fn ongoing_enrollment_is_not_competed_by_a_recovery_export() {
    let a = Db::new("a");
    let b = Db::new("b");
    pair(&a, &b);
    a.store.begin_snapshot_export("enrollment", "b", 1).unwrap();
    a.flag("b");
    assert!(a.store.claim_sync_resnapshot("b", 1).unwrap().is_none());
    assert_eq!(a.export_state("enrollment").as_deref(), Some("building"));
}

#[test]
fn recovery_never_claims_self_unknown_or_revoked_members() {
    let a = Db::new("a");
    let b = Db::new("b");
    pair(&a, &b);
    for member in ["a", "ghost"] {
        a.flag(member);
        assert!(a.store.claim_sync_resnapshot(member, 1).unwrap().is_none());
    }
    a.flag("b");
    a.store
        .connection
        .execute("UPDATE sync_members SET active=0 WHERE device_id='b'", [])
        .unwrap();
    assert!(a.store.claim_sync_resnapshot("b", 1).unwrap().is_none());
}

#[test]
fn acknowledged_export_does_not_satisfy_a_later_recovery_generation() {
    let a = Db::new("a");
    let b = Db::new("b");
    pair(&a, &b);
    a.capture_n("pre", 7);
    a.flag("b");
    let first = a.store.claim_sync_resnapshot("b", 1).unwrap().unwrap();
    a.capture_n("post", 3);
    a.mark_export_ready(&first.snapshot_id);
    a.store
        .acknowledge_snapshot_export(
            "b",
            &first.snapshot_id,
            &format!("snapshot-end:{}", first.snapshot_id),
            &a.end_wire_hash(&first.snapshot_id),
        )
        .unwrap();
    assert_eq!(a.watermark("b"), Some(7));
    assert!(!a.flagged("b"));
    a.flag("b");
    // Even before the next tick prepares a recovery, a duplicate old ack
    // cannot erase the newly detected history gap.
    a.store
        .acknowledge_snapshot_export(
            "b",
            &first.snapshot_id,
            &format!("snapshot-end:{}", first.snapshot_id),
            &a.end_wire_hash(&first.snapshot_id),
        )
        .unwrap();
    assert!(a.flagged("b"));
    let second = a.store.claim_sync_resnapshot("b", 1).unwrap().unwrap();
    assert_ne!(first.snapshot_id, second.snapshot_id);
    a.store
        .acknowledge_snapshot_export(
            "b",
            &first.snapshot_id,
            &format!("snapshot-end:{}", first.snapshot_id),
            &a.end_wire_hash(&first.snapshot_id),
        )
        .unwrap();
    assert!(a.flagged("b"));
    assert_eq!(a.watermark("b"), Some(7));
}
