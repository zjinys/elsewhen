//! S03 lifecycle — automatic re-snapshot scheduling for members flagged
//! `needs_resnapshot` (see `gc.rs` for the flagging/watermark semantics).
//!
//! A recovery is represented by its snapshot export, including immutable cached
//! bytes, upload progress and application acknowledgement. There is no parallel
//! request/nonce state. Only one recovery export per recipient may be pending.
//! Live receivers still require staging; snapshots never overwrite local input.

use anyhow::{Context, Result};
use rusqlite::OptionalExtension;

use crate::storage::Store;
use crate::sync::protocol::validate_id;

/// building 导出多久没有进展就判定卡死（毫秒）。
///
/// 卡死的根源（2026-11-12 事故）：blob 数据面的分片上传**不在**信箱 outbox 里，
/// 「在途导出交给 outbox 重试」的前提对它不成立——接收端不 ack 时发送端每拍
/// 等满 `window_wait_ms` 就收手，没有任何路径会推它。relay 侧 blob 的无进展
/// TTL 是 30 分钟，分片被回收后这份导出永远不可能再被 ack，必须在这里接手。
/// 取 35 分钟：略大于 relay TTL，保证判定卡死时 relay 侧也一定已经回收，
/// 续传从零重传（blob_open created）不会留下半新半旧的片。
const EXPORT_STALL_MS: i64 = 35 * 60 * 1000;

/// A claimed re-snapshot: build exactly one export under this id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResnapshotClaim {
    pub member_device_id: String,
    pub snapshot_id: String,
}

/// Read-only per-member re-snapshot state for status reporting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResnapshotState {
    pub member_device_id: String,
    /// Pending recovery export id, if one has been prepared.
    pub snapshot_id: Option<String>,
    /// `building`/`ready` while the matching export is in flight; `None` when
    /// the flag is set but no export has been staged yet (or the last attempt
    /// aborted and the next tick prepares a fresh export).
    pub export_state: Option<String>,
}

impl Store {
    /// Claim the re-snapshot for one flagged member, or return `None` when no
    /// transfer may proceed (not flagged, revoked, self, or awaiting receipt).
    /// Cached and unchanged preparations resume immediately after restart.
    pub(crate) fn claim_sync_resnapshot(
        &self,
        member: &str,
        key_version: u64,
    ) -> Result<Option<ResnapshotClaim>> {
        validate_id(member)?;
        let tx = self.begin_write_transaction()?;
        let identity = self.sync_identity()?.context("sync_not_initialized")?;
        if member == identity.device_id {
            if let Some(tx) = tx {
                tx.commit()?;
            }
            return Ok(None);
        }
        let active: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM sync_members WHERE device_id=?1 AND active=1)",
            [member],
            |r| r.get(0),
        )?;
        let flagged: bool = self
            .connection
            .query_row(
                "SELECT needs_resnapshot FROM sync_member_state WHERE device_id=?1",
                [member],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .map(|v| v != 0)
            .unwrap_or(false);
        if !active || !flagged {
            if let Some(tx) = tx {
                tx.commit()?;
            }
            return Ok(None);
        }
        let enrollment_in_flight: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM sync_snapshot_exports WHERE recipient_device_id=?1 AND recovery_pending=0 AND state IN ('building','ready'))", [member], |r|r.get(0),
        )?;
        if enrollment_in_flight {
            if let Some(tx) = tx {
                tx.commit()?;
            }
            return Ok(None);
        }
        let current: Option<(String, String, i64, i64)> = self.connection.query_row(
            "SELECT id,state,progress_at,blob_clock FROM sync_snapshot_exports WHERE recipient_device_id=?1 AND recovery_pending=1 ORDER BY rowid DESC LIMIT 1",
            [member], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
        ).optional()?;
        if let Some((id, state, progress, clock)) = current {
            let cached = self.snapshot_export_cached(&id)?;
            if state == "ready" {
                if let Some(tx) = tx {
                    tx.commit()?;
                }
                return Ok(None);
            }
            if cached
                || (state == "building"
                    && clock == self.replica_logical_clock()?
                    && progress > 0
                    && chrono::Utc::now().timestamp_millis() - progress <= EXPORT_STALL_MS)
            {
                if let Some(tx) = tx {
                    tx.commit()?;
                }
                return Ok(Some(ResnapshotClaim {
                    member_device_id: member.into(),
                    snapshot_id: id,
                }));
            }
            self.abort_snapshot_export(&id)?;
            self.connection.execute(
                "UPDATE sync_snapshot_exports SET recovery_pending=0 WHERE id=?1",
                [&id],
            )?;
        }
        // A transfer is the durable recovery request. Random IDs isolate generations;
        // no second request table or persistent nonce can conflict with enrollment.
        let snapshot_id = format!("resnap-{}", uuid::Uuid::new_v4());
        self.begin_snapshot_export(&snapshot_id, member, key_version)?;
        self.connection.execute(
            "UPDATE sync_snapshot_exports SET recovery_pending=1 WHERE id=?1",
            [&snapshot_id],
        )?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(Some(ResnapshotClaim {
            member_device_id: member.into(),
            snapshot_id,
        }))
    }

    /// Read-only state of every flagged member for status surfaces.
    pub(crate) fn sync_resnapshot_states(&self) -> Result<Vec<ResnapshotState>> {
        let mut stmt = self.connection.prepare(
            "SELECT s.device_id,e.id,e.state FROM sync_member_state s
             LEFT JOIN sync_snapshot_exports e ON e.recipient_device_id=s.device_id AND e.recovery_pending=1
             WHERE s.needs_resnapshot=1 ORDER BY s.device_id",
        )?;
        Ok(stmt
            .query_map([], |r| {
                Ok(ResnapshotState {
                    member_device_id: r.get(0)?,
                    snapshot_id: r.get(1)?,
                    export_state: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }
}
