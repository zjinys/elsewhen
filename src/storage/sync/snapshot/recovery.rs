//! Active-member recovery validates in a disposable staging database, then
//! merges under the live write lock. No SQLite file or live identity is replaced.
use super::*;

impl Store {
    /// A recovered local candidate was never an owner receipt. Explicit review
    /// accepting it creates a new operation against the displayed owner head.
    pub(crate) fn republish_recovered_conflict(
        &self,
        op: &SyncOperation,
        kind: &str,
        id: &str,
        base: Option<String>,
    ) -> Result<()> {
        let Some(identity) = self.sync_identity()? else {
            return Ok(());
        };
        if op.origin_stream_id != identity.stream_id {
            return Ok(());
        }
        let mut mutation = op.mutation.clone();
        let deleted = match &mut mutation {
            crate::sync::protocol::SyncMutation::TodoChanged {
                base_revision,
                deleted,
                ..
            }
            | crate::sync::protocol::SyncMutation::HabitNudgeChanged {
                base_revision,
                deleted,
                ..
            }
            | crate::sync::protocol::SyncMutation::PlanChanged {
                base_revision,
                deleted,
                ..
            }
            | crate::sync::protocol::SyncMutation::RuleChanged {
                base_revision,
                deleted,
                ..
            }
            | crate::sync::protocol::SyncMutation::WikiPageChanged {
                base_revision,
                deleted,
                ..
            } => {
                *base_revision = base;
                *deleted
            }
            crate::sync::protocol::SyncMutation::PersonalMemoryChanged {
                base_revision, ..
            }
            | crate::sync::protocol::SyncMutation::GoalChanged { base_revision, .. }
            | crate::sync::protocol::SyncMutation::WikiPageRenamed { base_revision, .. } => {
                *base_revision = base;
                false
            }
            _ => return Ok(()),
        };
        if let Some(revision) = self.append_sync_mutation(mutation)? {
            self.sync_set_head(kind, id, &revision, deleted)?;
        }
        Ok(())
    }

    pub(crate) fn active_snapshot_recovery(&self, id: &str, source: &str) -> Result<bool> {
        if !id.starts_with("resnap-") || !self.has_sync_authority()? {
            return Ok(false);
        }
        let identity = self.sync_identity()?.context("sync_not_initialized")?;
        ensure!(
            source == self.sync_pinned_authority()?.owner.device_id && source != identity.device_id,
            "sync_recovery_owner_required"
        );
        self.require_local_sync_membership()?;
        Ok(true)
    }

    pub(crate) fn restore_active_snapshot(
        &self,
        manifest: &SnapshotManifest,
        encrypted: &[u8],
        key: &ContentKey,
        public: &[u8; 32],
    ) -> Result<bool> {
        // Called with the live transaction already locked. Capture the *current*
        // local tail here, including writes made while chunks were downloading.
        ensure!(
            !self.connection.is_autocommit(),
            "sync_requires_domain_transaction"
        );
        self.require_background_quiescent_for_sync()?;
        loop {
            self.flush_reading_artifact_sync()?;
            let dirty:bool=self.connection.query_row("SELECT EXISTS(SELECT 1 FROM memory_sync_dirty UNION ALL SELECT 1 FROM translation_sync_dirty)",[],|r|r.get(0))?;
            if !dirty {
                break;
            }
        }
        let identity = self.sync_identity()?.context("sync_not_initialized")?;
        let covered = manifest
            .frontiers
            .get(&identity.stream_id)
            .copied()
            .unwrap_or(0);
        let local_sequence: i64 =
            self.connection
                .query_row("SELECT next_sequence-1 FROM sync_replica", [], |r| r.get(0))?;
        ensure!(
            covered <= local_sequence,
            "sync_recovery_local_frontier_ahead"
        );
        // A snapshot downloaded while another peer advanced a foreign stream
        // cannot move its domain state backwards. Obtain a newer checkpoint.
        let frontiers = self
            .connection
            .prepare("SELECT origin_stream_id,applied_sequence FROM sync_frontiers")?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (stream, sequence) in frontiers {
            if stream != identity.stream_id {
                ensure!(
                    sequence <= manifest.frontiers.get(&stream).copied().unwrap_or(0),
                    "sync_recovery_snapshot_stale"
                );
            }
        }
        let tail=self.connection.prepare("SELECT payload FROM sync_operations WHERE local=1 AND origin_stream_id=?1 AND origin_sequence>?2 ORDER BY origin_sequence")?.query_map(params![identity.stream_id,covered],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let operations = tail
            .iter()
            .map(|raw| SyncOperation::decode(raw.as_bytes()))
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            operations.len() as i64 == local_sequence - covered
                && operations
                    .iter()
                    .enumerate()
                    .all(|(index, op)| op.origin_sequence == covered + index as i64 + 1),
            "sync_recovery_local_tail_missing"
        );
        let count: i64 = self.connection.query_row(
            "SELECT count(*) FROM sync_snapshot_chunks WHERE snapshot_id=?1",
            [&manifest.id],
            |r| r.get(0),
        )?;
        if count < manifest.chunks as i64 {
            return Ok(false);
        }
        let directory = self
            .path
            .parent()
            .context("sync_recovery_data_dir_missing")?
            .join(format!(".snapshot-recovery-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory)?;
        #[cfg(unix)]
        crate::config::set_unix_permissions(&directory, 0o700)?;
        let path = directory.join("staging.db");
        let outcome = (|| -> Result<bool> {
            let stage = Store::open(&path)?;
            stage.initialize_sync_replica(&identity)?;
            // Staging has no independent authority until these records have
            // been copied from the current authenticated live boundary.
            for table in [
                "sync_authority",
                "sync_authority_versions",
                "sync_member_keys",
                "sync_members",
            ] {
                if table == "sync_authority" {
                    stage.connection.execute("DELETE FROM sync_authority", [])?;
                }
                copy_rows(&self.connection, &stage.connection, table, false)?;
            }
            // The stage-only marker allows our already-confirmed stream prefix.
            stage.connection.execute(
                "INSERT INTO app_meta(key,value) VALUES('sync_recovery_stage','true')",
                [],
            )?;
            stage.begin_snapshot_import(
                &manifest.id,
                &manifest.source_device_id,
                manifest.key_version,
            )?;
            let chunks=self.connection.prepare("SELECT chunk_index,encrypted_chunk FROM sync_snapshot_chunks WHERE snapshot_id=?1 ORDER BY chunk_index")?.query_map([&manifest.id],|r|Ok((r.get::<_,i64>(0)? as usize,r.get::<_,Vec<u8>>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            for (index, chunk) in chunks {
                stage.stage_snapshot_chunk(
                    &manifest.id,
                    index,
                    &manifest.source_device_id,
                    manifest.key_version,
                    &chunk,
                    key,
                    public,
                )?;
            }
            ensure!(
                stage.publish_snapshot(
                    &manifest.id,
                    &manifest.source_device_id,
                    manifest.key_version,
                    encrypted,
                    key,
                    public
                )?,
                "sync_recovery_incomplete"
            );
            let tx = stage.begin_write_transaction()?;
            for op in &operations {
                stage.connection.execute("INSERT INTO sync_operations(op_id,origin_device_id,origin_stream_id,origin_sequence,payload,payload_hash,local,state) VALUES(?1,?2,?3,?4,?5,?6,1,'applied')",params![op.op_id,op.origin_device_id,op.origin_stream_id,op.origin_sequence,serde_json::to_string(op)?,super::super::hash(serde_json::to_string(op)?.as_bytes())])?;
                match stage.apply_sync_mutation(op)? {
                    super::super::Apply::Waiting => {
                        anyhow::bail!("sync_recovery_local_dependency_missing")
                    }
                    super::super::Apply::Conflict {
                        kind,
                        id,
                        revision,
                        reason,
                    } => {
                        // Preserve the original local candidate for explicit
                        // review against the owner's snapshot revision. Both
                        // payload and evidence remain bound to the original op.
                        stage.connection.execute(
                            "UPDATE sync_operations SET state='conflict' WHERE op_id=?1",
                            [&op.op_id],
                        )?;
                        stage.connection.execute("INSERT INTO sync_conflicts(op_id,object_kind,object_id,current_revision,reason) VALUES(?1,?2,?3,?4,?5)",params![op.op_id,kind,id,revision,reason])?;
                    }
                    super::super::Apply::Applied => {}
                }
            }
            // Never silently overwrite an untracked manual wiki change.
            let protected = self
                .connection
                .prepare("SELECT id,content_md FROM wiki_pages WHERE human_edited_at IS NOT NULL OR opinion IS NOT NULL OR EXISTS(SELECT 1 FROM knowledge_maintenance_reviews r WHERE r.page_id=wiki_pages.id)")?
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for (id, body) in protected {
                let current: Option<String> = stage
                    .connection
                    .query_row("SELECT content_md FROM wiki_pages WHERE id=?1", [id], |r| {
                        r.get(0)
                    })
                    .optional()?;
                ensure!(
                    current.as_deref() == Some(&body),
                    "sync_recovery_protected_manual_content"
                );
            }
            // Preserve local-only raw facts as facts, never synthesize an op.
            // A missing local conversation/input requires its original tail.
            for table in ["events", "conversations", "messages", "input_records"] {
                ensure_local_rows_covered(&self.connection, &stage.connection, table)?;
            }
            if let Some(tx) = tx {
                tx.commit()?;
            }
            // All asset bytes were verified in the stage directory. Existing
            // paths must match, so an unsuccessful recovery cannot replace a
            // live file outside the SQLite transaction.
            let assets = stage
                .connection
                .prepare("SELECT rel,sha256 FROM wiki_assets")?
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for (rel, digest) in &assets {
                ensure!(
                    crate::storage::wiki_images::rel_is_valid(rel),
                    "sync_recovery_asset_invalid"
                );
                let target = self.path.parent().unwrap().join(rel);
                if target.exists() {
                    ensure!(
                        super::super::hash(&std::fs::read(&target)?) == *digest,
                        "sync_recovery_asset_conflict"
                    );
                }
            }
            self.connection
                .execute_batch("PRAGMA defer_foreign_keys=ON")?;
            // A tombstone may remove only a tracked revision already known to
            // the owner. Untracked edits and confirmed rules require review.
            let deleted = stage
                .connection
                .prepare("SELECT object_kind,object_id FROM sync_object_heads WHERE deleted=1")?
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for (kind, id) in &deleted {
                let table = domain_table(kind)?;
                let exists: bool = self.connection.query_row(
                    &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id=?1)"),
                    [id],
                    |r| r.get(0),
                )?;
                if !exists {
                    continue;
                }
                let head = self.sync_object_head(kind, id)?;
                let known = if let Some((revision, _)) = head {
                    stage.connection.query_row("SELECT EXISTS(SELECT 1 FROM sync_known_revisions WHERE object_kind=?1 AND object_id=?2 AND revision_id=?3)",params![kind,id,revision],|r|r.get::<_,bool>(0))?
                } else {
                    false
                };
                ensure!(known, "sync_recovery_deletion_review_required");
                if kind == "rule" {
                    let active: bool = self.connection.query_row(
                        "SELECT status='active' FROM rules WHERE id=?1",
                        [id],
                        |r| r.get(0),
                    )?;
                    ensure!(!active, "sync_recovery_protected_rule");
                }
                self.connection
                    .execute(&format!("DELETE FROM {table} WHERE id=?1"), [id])?;
            }
            // Confirmed rules and explicit knowledge decisions cannot be
            // changed merely because a recovery snapshot is newer.
            let rules = self
                .connection
                .prepare("SELECT id,content FROM rules WHERE status='active'")?
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for (id, content) in rules {
                let incoming: Option<(String, String)> = stage
                    .connection
                    .query_row("SELECT content,status FROM rules WHERE id=?1", [id], |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })
                    .optional()?;
                ensure!(
                    incoming
                        .as_ref()
                        .is_some_and(|(text, status)| text == &content && status == "active"),
                    "sync_recovery_protected_rule"
                );
            }
            let decisions = self
                .connection
                .prepare("SELECT id,opinion FROM wiki_pages WHERE opinion IS NOT NULL")?
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for (id, opinion) in decisions {
                let incoming: Option<Option<String>> = stage
                    .connection
                    .query_row("SELECT opinion FROM wiki_pages WHERE id=?1", [id], |r| {
                        r.get(0)
                    })
                    .optional()?;
                ensure!(
                    incoming.flatten().as_deref() == Some(opinion.as_str()),
                    "sync_recovery_protected_decision"
                );
            }
            // Historical identities independently verified in staging remain
            // available to validate restored facts on this existing recipient.
            copy_rows(
                &stage.connection,
                &self.connection,
                "sync_member_keys",
                true,
            )?;
            let claims=self.connection.prepare("SELECT id FROM personal_memory_claims WHERE state IN ('active','deleted','dismissed') OR pinned=1 OR excluded=1")?.query_map([],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
            let document = self.narrative_document()?;
            if !document.forgotten.is_empty() || document.paragraphs.iter().any(|p| p.manual) {
                ensure!(self.sync_memory_document("document:personal")? == stage.sync_memory_document("document:personal")?, "sync_recovery_memory_review_required");
            }
            for claim in claims {
                let id = format!("claim:{claim}");
                ensure!(
                    self.sync_memory_document(&id)? == stage.sync_memory_document(&id)?,
                    "sync_recovery_memory_review_required"
                );
            }
            // One fixed allowlist; local secrets, memory permits, queues and
            // execution leases never cross this boundary.
            for table in SNAPSHOT_CARRIED_TABLES {
                if matches!(*table, "sync_wire_outbox" | "ai_provider_configs") {
                    continue;
                }
                copy_rows(&stage.connection, &self.connection, table, true)?;
            }
            // Local tail rows already exist in live; carry their conflict state
            // without changing the original payload or acknowledgement status.
            for op in &operations {
                let conflict: bool = stage.connection.query_row(
                    "SELECT state='conflict' FROM sync_operations WHERE op_id=?1",
                    [&op.op_id],
                    |r| r.get(0),
                )?;
                if conflict {
                    self.connection.execute(
                        "UPDATE sync_operations SET state='conflict' WHERE op_id=?1",
                        [&op.op_id],
                    )?;
                }
            }
            // Provider changes use the existing separately reviewed encrypted
            // bundle channel; recovery cannot silently overwrite local config.
            self.ensure_sync_provider_baseline()?;
            let local = self.current_provider_bundle()?;
            let incoming = stage.current_provider_bundle()?;
            ensure!(
                serde_json::to_value(&local.profiles)? == serde_json::to_value(&incoming.profiles)?
                    && local.active_id == incoming.active_id
                    && local.failover_order == incoming.failover_order,
                "sync_recovery_provider_review_required"
            );
            for (stream, sequence) in &manifest.frontiers {
                self.connection.execute("INSERT INTO sync_frontiers(origin_stream_id,applied_sequence) VALUES(?1,?2) ON CONFLICT(origin_stream_id) DO UPDATE SET applied_sequence=MAX(applied_sequence,excluded.applied_sequence)",params![stream,sequence])?;
            }
            self.connection.execute(
                "UPDATE sync_replica SET logical_clock=MAX(logical_clock,?1) WHERE singleton=1",
                [manifest.logical_clock],
            )?;
            for (rel, digest) in &assets {
                let source = directory.join(rel);
                if source.is_file() {
                    let bytes = std::fs::read(&source)?;
                    ensure!(
                        super::super::hash(&bytes) == *digest,
                        "sync_recovery_asset_invalid"
                    );
                    let target = self.path.parent().unwrap().join(rel);
                    if !target.exists() {
                        std::fs::create_dir_all(target.parent().unwrap())?;
                        // Stage and live are on the same filesystem. Linking a
                        // verified complete file publishes it atomically without
                        // replacing an existing path or leaving partial bytes.
                        match std::fs::hard_link(&source, &target) {
                            Ok(()) => std::fs::File::open(target.parent().unwrap())?.sync_all()?,
                            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                                ensure!(
                                    super::super::hash(&std::fs::read(&target)?) == *digest,
                                    "sync_recovery_asset_conflict"
                                );
                            }
                            Err(error) => return Err(error.into()),
                        }
                    }
                }
            }
            self.connection.execute(
                "UPDATE sync_snapshots SET state='applied' WHERE id=?1",
                [&manifest.id],
            )?;
            Ok(true)
        })();
        // This directory contains only this attempt's disposable DB and assets.
        let _ = std::fs::remove_dir_all(&directory);
        outcome
    }
}

fn columns(connection: &rusqlite::Connection, table: &str) -> Result<Vec<(String, bool)>> {
    Ok(connection
        .prepare(&format!("PRAGMA table_info(\"{table}\")"))?
        .query_map([], |r| {
            Ok((r.get::<_, String>(1)?, r.get::<_, i64>(5)? > 0))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(super) fn copy_rows(
    source: &rusqlite::Connection,
    target: &rusqlite::Connection,
    table: &str,
    protect_events: bool,
) -> Result<()> {
    ensure!(
        SNAPSHOT_CARRIED_TABLES.contains(&table)
            || matches!(
                table,
                "sync_authority" | "sync_authority_versions" | "sync_member_keys"
            ),
        "sync_recovery_table_invalid"
    );
    let columns = columns(source, table)?;
    let names = columns
        .iter()
        .map(|(name, _)| format!("\"{name}\""))
        .collect::<Vec<_>>();
    let keys = columns
        .iter()
        .filter(|(_, key)| *key)
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>();
    ensure!(!keys.is_empty(), "sync_recovery_table_without_key");
    let updates = columns
        .iter()
        .filter(|(name, key)| {
            !*key
                && !(table == "events"
                    && [
                        "occurred_at",
                        "recorded_at",
                        "raw_text",
                        "source",
                        "created_at",
                    ]
                    .contains(&name.as_str()))
        })
        .map(|(name, _)| format!("\"{name}\"=excluded.\"{name}\""))
        .collect::<Vec<_>>();
    let conflict = if table == "translation_artifacts" {
        "DO UPDATE SET translated_text=excluded.translated_text,lease_owner=NULL,lease_until=NULL WHERE translation_artifacts.translated_text IS NULL AND excluded.translated_text IS NOT NULL".to_string()
    } else if matches!(
        table,
        "sync_operations"
            | "sync_members"
            | "knowledge_sources"
            | "knowledge_reading_states"
            | "knowledge_maintenance_reviews"
            | "mcp_servers"
            | "message_response_links"
            | "input_records"
            | "messages"
            | "event_analyses"
            | "event_recordability_decisions"
            | "wiki_revisions"
            | "personal_memory_decisions"
    ) || updates.is_empty()
    {
        "DO NOTHING".to_string()
    } else {
        format!("DO UPDATE SET {}", updates.join(","))
    };
    let insert = format!(
        "INSERT INTO \"{table}\"({}) VALUES({}) ON CONFLICT({}) {conflict}",
        names.join(","),
        (1..=columns.len())
            .map(|index| format!("?{index}"))
            .collect::<Vec<_>>()
            .join(","),
        keys.iter()
            .map(|key| format!("\"{key}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    let mut query = source.prepare(&format!("SELECT {} FROM \"{table}\"", names.join(",")))?;
    let mut rows = query.query([])?;
    let mut write = target.prepare(&insert)?;
    while let Some(row) = rows.next()? {
        let values = (0..columns.len())
            .map(|index| row.get::<_, rusqlite::types::Value>(index))
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if protect_events && matches!(table, "messages" | "input_records") {
            let predicates = keys
                .iter()
                .enumerate()
                .map(|(index, name)| format!("\"{name}\"=?{}", index + 1))
                .collect::<Vec<_>>()
                .join(" AND ");
            let key_values = columns
                .iter()
                .enumerate()
                .filter(|(_, (_, key))| *key)
                .map(|(index, _)| &values[index])
                .collect::<Vec<_>>();
            let existing = target
                .query_row(
                    &format!(
                        "SELECT {} FROM \"{table}\" WHERE {predicates}",
                        names.join(",")
                    ),
                    rusqlite::params_from_iter(key_values),
                    |r| {
                        (0..columns.len())
                            .map(|index| r.get::<_, rusqlite::types::Value>(index))
                            .collect::<rusqlite::Result<Vec<_>>>()
                    },
                )
                .optional()?;
            if let Some(existing) = existing {
                let protected = if table == "messages" {
                    &[
                        "id",
                        "conversation_id",
                        "parent_message_id",
                        "role",
                        "content",
                        "created_at",
                        "kind",
                        "ref",
                    ][..]
                } else {
                    &[
                        "id",
                        "raw_text",
                        "source",
                        "event_id",
                        "message_id",
                        "todo_context",
                        "idempotency_key",
                        "created_at",
                    ][..]
                };
                ensure!(
                    columns
                        .iter()
                        .enumerate()
                        .filter(|(_, (name, _))| protected.contains(&name.as_str()))
                        .all(|(index, _)| existing[index] == values[index]),
                    "sync_recovery_immutable_input_conflict"
                );
            }
        }
        if protect_events && table == "events" {
            let id = columns.iter().position(|(name, _)| name == "id").unwrap();
            let original = [
                "raw_text",
                "recorded_at",
                "occurred_at",
                "source",
                "created_at",
            ];
            let existing=target.query_row("SELECT raw_text,recorded_at,occurred_at,source,created_at FROM events WHERE id=?1",[&values[id]],|r|(0..5).map(|index|r.get::<_,rusqlite::types::Value>(index)).collect::<rusqlite::Result<Vec<_>>>()).optional()?;
            if let Some(existing) = existing {
                ensure!(
                    original.iter().enumerate().all(|(index, name)| columns
                        .iter()
                        .position(|(column, _)| column == name)
                        .is_some_and(|column| values[column] == existing[index])),
                    "sync_event_content_conflict"
                );
            }
        }
        write.execute(rusqlite::params_from_iter(values))?;
    }
    Ok(())
}

fn ensure_local_rows_covered(
    live: &rusqlite::Connection,
    stage: &rusqlite::Connection,
    table: &str,
) -> Result<()> {
    let ids = live
        .prepare(&format!("SELECT id FROM \"{table}\""))?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        let exists: bool = stage.query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM \"{table}\" WHERE id=?1)"),
            [id],
            |r| r.get(0),
        )?;
        ensure!(exists, "sync_recovery_uncovered_local_input");
    }
    Ok(())
}
