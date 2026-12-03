-- The transfer itself owns recovery; remove the parallel request state.
ALTER TABLE sync_snapshot_exports ADD COLUMN recovery_pending INTEGER NOT NULL DEFAULT 0 CHECK(recovery_pending IN (0,1));
UPDATE sync_snapshot_exports SET recovery_pending=1
WHERE state IN ('building','ready','aborted') AND id IN (
    SELECT snapshot_id FROM sync_resnapshot_requests WHERE open=1
);
CREATE UNIQUE INDEX sync_one_recovery_export ON sync_snapshot_exports(recipient_device_id) WHERE recovery_pending=1;
DROP TABLE sync_resnapshot_requests;
