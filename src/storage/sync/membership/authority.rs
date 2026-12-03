//! 同步权威与名册：初始化、锚定、固定 owner 加工权与已签名名册应用。

use super::*;

impl Store {
    pub(crate) fn has_sync_authority(&self) -> Result<bool> {
        Ok(self
            .connection
            .query_row("SELECT EXISTS(SELECT 1 FROM sync_authority)", [], |r| {
                r.get(0)
            })?)
    }

    /// 本机是否为同步名册的 owner（设置页里的「主设备」）。
    ///
    /// 尚未建立同步权威的单机安装没有 owner 概念，本机就是唯一设备；一旦
    /// 有了权威，只允许 owner 执行那些必须由单一设备负责的本地副作用。
    /// 已建同步副本但权威尚未落地的中间态（加入/恢复中）失败关闭。
    pub(crate) fn is_sync_owner_device(&self) -> Result<bool> {
        let identity = self.sync_identity()?;
        if !self.has_sync_authority()? {
            return Ok(identity.is_none());
        }
        let Some(identity) = identity else {
            return Ok(false);
        };
        Ok(identity.device_id == self.sync_pinned_authority()?.owner.device_id)
    }

    pub(crate) fn sync_pinned_authority(&self) -> Result<RosterAnchor> {
        let json: String = self.connection.query_row(
            "SELECT anchor FROM sync_authority WHERE singleton=1",
            [],
            |r| r.get(0),
        )?;
        let anchor: RosterAnchor = serde_json::from_str(&json)
            .map_err(|_| anyhow::anyhow!("sync_authority_record_invalid"))?;
        anchor.validate()?;
        Ok(anchor)
    }
    pub(crate) fn current_signed_roster(&self) -> Result<Option<SignedRoster>> {
        let bytes: Option<Vec<u8>> = self
            .connection
            .query_row(
                "SELECT signed_roster FROM sync_authority WHERE singleton=1",
                [],
                |r| r.get::<_, Option<Vec<u8>>>(0),
            )
            .optional()?
            .flatten();
        bytes
            .map(|bytes| SignedRoster::decode(&bytes, &self.sync_pinned_authority()?))
            .transpose()
    }
    pub(crate) fn sync_roster_anchor(&self) -> Result<RosterAnchor> {
        match self.current_signed_roster()? {
            Some(signed) => signed.roster.anchor(),
            None => self.sync_pinned_authority(),
        }
    }

    pub(crate) fn initialize_sync_authority(
        &self,
        owner: &PairingDevice,
        signer: &DeviceIdentity,
    ) -> Result<SignedRoster> {
        let tx = self.begin_write_transaction()?;
        let identity = self.sync_identity()?.context("sync_not_initialized")?;
        ensure!(
            identity.device_id == owner.device_id
                && identity.stream_id == owner.stream_id
                && identity.processor_device_id == owner.device_id
                && owner.signing_key == signer.public_key(),
            "sync_authority_owner_mismatch"
        );
        if self.has_sync_authority()? {
            let current = self
                .current_signed_roster()?
                .context("sync_authority_not_ready")?;
            ensure!(
                current.roster.owner == *owner,
                "sync_authority_already_pinned"
            );
            if let Some(tx) = tx {
                tx.commit()?;
            }
            return Ok(current);
        }
        let other: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM sync_members WHERE device_id!=?1)",
            [&owner.device_id],
            |r| r.get(0),
        )?;
        ensure!(!other, "sync_authority_requires_unshared_owner");
        let signed = SignedRoster::sign(
            MembershipRoster {
                version: 1,
                dataset_id: identity.dataset_id,
                owner: owner.clone(),
                revision: 1,
                processor_device_id: owner.device_id.clone(),
                members: vec![RosterMember {
                    device: owner.clone(),
                    active: true,
                }],
            },
            signer,
        )?;
        self.connection.execute(
            "INSERT INTO sync_authority(singleton,anchor,local_device) VALUES(1,?1,?2)",
            params![
                serde_json::to_string(&signed.roster.anchor()?)?,
                serde_json::to_string(owner)?
            ],
        )?;
        self.apply_signed_roster(&signed.encode()?)?;
        // A standalone non-default policy becomes owner-authenticated before
        // any paired device can receive its first snapshot.
        let policy = self.knowledge_language_policy()?;
        if policy.generation > 0 {
            self.set_knowledge_language_with_signer(
                &policy.output_locale,
                policy.generation,
                Some(signer),
            )?;
        }
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(signed)
    }

    /// Only the joiner's explicitly approved Noise result carries its owner root.
    /// Pinning deliberately disables membership until a signed grant arrives.
    pub(crate) fn pin_sync_authority_from_pair(&self, pair: &ApprovedPair) -> Result<()> {
        let anchor = pair
            .authority
            .as_ref()
            .context("sync_pairing_has_no_authority")?;
        anchor.validate()?;
        ensure!(
            anchor.owner == pair.peer && anchor.dataset_id == pair.dataset_id,
            "sync_pairing_authority_mismatch"
        );
        let tx = self.begin_write_transaction()?;
        let identity = self.sync_identity()?.context("sync_not_initialized")?;
        ensure!(
            identity.dataset_id == pair.dataset_id
                && identity.device_id == pair.local_device().device_id
                && identity.stream_id == pair.local_device().stream_id
                && identity.processor_device_id == anchor.owner.device_id,
            "sync_pairing_replica_mismatch"
        );
        if self.has_sync_authority()? {
            ensure!(
                self.sync_pinned_authority()? == *anchor,
                "sync_authority_already_pinned"
            );
        } else {
            self.ensure_empty_snapshot_target()?;
            self.connection.execute(
                "INSERT INTO sync_authority(singleton,anchor,local_device) VALUES(1,?1,?2)",
                params![
                    serde_json::to_string(anchor)?,
                    serde_json::to_string(pair.local_device())?
                ],
            )?;
            self.connection
                .execute("UPDATE sync_members SET active=0", [])?;
        }
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(())
    }

    /// A roster is complete state. Skipped revisions are safe only because every
    /// previously known identity and irreversible revocation must be retained.
    pub(crate) fn sync_member_active(&self, device: &str) -> Result<bool> {
        let active: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM sync_members WHERE device_id=?1 AND active=1)",
            params![device],
            |r| r.get(0),
        )?;
        Ok(active)
    }

    pub(crate) fn apply_signed_roster(&self, bytes: &[u8]) -> Result<bool> {
        let tx = self.begin_write_transaction()?;
        let signed = SignedRoster::decode(bytes, &self.sync_pinned_authority()?)?;
        let roster = &signed.roster;
        let digest = roster.digest()?;
        let known: Option<String> = self
            .connection
            .query_row(
                "SELECT digest FROM sync_authority_versions WHERE revision=?1",
                [roster.revision as i64],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(known) = known {
            ensure!(known == digest, "sync_membership_version_content_conflict");
            if let Some(tx) = tx {
                tx.commit()?;
            }
            return Ok(false);
        }
        if let Some(previous) = self.current_signed_roster()? {
            if roster.revision < previous.roster.revision {
                self.connection.execute(
                    "INSERT INTO sync_authority_versions(revision,digest) VALUES(?1,?2)",
                    params![roster.revision as i64, digest],
                )?;
                if let Some(tx) = tx {
                    tx.commit()?;
                }
                return Ok(false);
            }
            roster.validate_successor(&previous.roster)?;
        }
        let identity = self.sync_identity()?.context("sync_not_initialized")?;
        ensure!(
            roster.dataset_id == identity.dataset_id,
            "sync_dataset_mismatch"
        );

        let local_json: String = self.connection.query_row(
            "SELECT local_device FROM sync_authority WHERE singleton=1",
            [],
            |r| r.get(0),
        )?;
        let local: PairingDevice = serde_json::from_str(&local_json)?;
        if let Some(member) = roster
            .members
            .iter()
            .find(|m| m.device.device_id == identity.device_id)
        {
            ensure!(
                same_identity(&member.device, &local),
                "sync_membership_local_key_mismatch"
            );
        }
        // Historical keys are tombstones and snapshot evidence, not current grants.
        for member in &roster.members {
            let known: Option<(String, Vec<u8>, bool)> = self
                .connection
                .query_row(
                    "SELECT stream_id,signing_key,active FROM sync_member_keys WHERE device_id=?1",
                    [&member.device.device_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            if let Some((stream, key, active)) = known {
                ensure!(
                    stream == member.device.stream_id && key == member.device.signing_key,
                    "sync_membership_identity_changed"
                );
                ensure!(
                    active || !member.active,
                    "sync_membership_revoked_identity_reused"
                );
            }
        }
        self.connection
            .execute("UPDATE sync_member_keys SET active=0", [])?;
        self.connection
            .execute("UPDATE sync_members SET active=0", [])?;
        for member in &roster.members {
            let device = &member.device;
            let previous: Option<String> = self
                .connection
                .query_row(
                    "SELECT device_id FROM sync_members WHERE stream_id=?1",
                    [&device.stream_id],
                    |r| r.get(0),
                )
                .optional()?;
            ensure!(
                previous.as_deref().is_none_or(|id| id == device.device_id),
                "sync_stream_identity_conflict"
            );
            self.connection.execute("INSERT INTO sync_member_keys(device_id,stream_id,signing_key,active,source_proof) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(device_id) DO UPDATE SET active=excluded.active,source_proof=excluded.source_proof",params![device.device_id,device.stream_id,device.signing_key.as_slice(),member.active,signed.encode()?])?;
            self.connection.execute("INSERT INTO sync_members(device_id,stream_id,active) VALUES(?1,?2,?3) ON CONFLICT(stream_id) DO UPDATE SET active=excluded.active",params![device.device_id,device.stream_id,member.active])?;
            self.connection.execute(
                "INSERT OR IGNORE INTO sync_frontiers(origin_stream_id) VALUES(?1)",
                [&device.stream_id],
            )?;
            if member.active
                && device.device_id != identity.device_id
                && (identity.device_id == roster.owner.device_id
                    || device.device_id == roster.owner.device_id)
            {
                self.connection.execute("INSERT OR IGNORE INTO sync_outbox(op_id,recipient_device_id) SELECT op_id,?1 FROM sync_operations WHERE origin_device_id!=?1 AND (local=1 OR (?2 AND state IN ('applied','conflict')))",params![device.device_id, identity.device_id == roster.owner.device_id])?;
            }
        }
        self.connection.execute(
            "UPDATE sync_authority SET signed_roster=?1 WHERE singleton=1",
            [signed.encode()?],
        )?;
        self.connection.execute(
            "INSERT INTO sync_authority_versions(revision,digest) VALUES(?1,?2)",
            params![roster.revision as i64, digest],
        )?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(true)
    }
}
