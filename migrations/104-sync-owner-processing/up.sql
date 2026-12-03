-- The pinned owner is the sole processor. Delete the independent handoff state
-- machine; changing membership still invalidates in-flight background leases.
DROP VIEW sync_background_permission;
CREATE VIEW sync_background_permission AS
SELECT (
    NOT EXISTS(SELECT 1 FROM sync_replica)
    OR EXISTS(
        SELECT 1 FROM sync_replica r
        JOIN sync_members m ON m.device_id=r.device_id AND m.stream_id=r.stream_id
        WHERE r.processor_device_id=r.device_id AND m.active=1
          AND (NOT EXISTS(SELECT 1 FROM sync_authority)
               OR EXISTS(SELECT 1 FROM sync_authority a
                 WHERE json_extract(a.anchor,'$.owner.device_id')=r.device_id))
          AND NOT EXISTS(
              SELECT 1 FROM sync_snapshot_target t JOIN sync_snapshots s ON s.id=t.snapshot_id
              WHERE s.state='staging'
          )
    )
) AND EXISTS(
    SELECT 1 FROM dataset_content_language p
    WHERE p.singleton=1 AND elsewhen_language_policy_supported(p.output_locale,p.policy_version)=1
) AS allowed;
DROP TABLE sync_processor_handoffs;
DROP TABLE sync_processor_state;
