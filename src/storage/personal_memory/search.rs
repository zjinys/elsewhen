use super::*;

impl Store {
    pub(crate) fn memory_receipt(
        &self,
        request: &str,
        attempt: &str,
        claim: &Claim,
        kind: &str,
        outcome: &str,
    ) -> Result<()> {
        self.connection.execute("INSERT INTO personal_memory_receipts(attempt_id,request_id,claim_id,claim_version,access_kind,outcome,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(attempt_id,claim_id,claim_version,access_kind) DO UPDATE SET outcome=excluded.outcome",params![attempt,request,claim.id,claim.version,kind,outcome,now()])?;
        Ok(())
    }

    pub(crate) fn memory_page_access(
        &self,
        slug: &str,
        request: &str,
        attempt: &str,
        kind: &str,
    ) -> Result<()> {
        let claims = self
            .connection
            .prepare(&format!(
                "SELECT {COLUMNS} FROM personal_memory_claims WHERE page_slug=?1 AND state='active'"
            ))?
            .query_map([slug], row_claim)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for claim in claims {
            if claim.confirmed_hash.as_deref() == Some(&claim.body_hash)
                && self.memory_validity(&claim)? == "current"
            {
                self.memory_receipt(request, attempt, &claim, kind, "sent")?;
            }
        }
        Ok(())
    }

    pub(crate) fn memory_page_current(&self, slug: &str) -> Result<bool> {
        let claims = self
            .connection
            .prepare(&format!(
                "SELECT {COLUMNS} FROM personal_memory_claims WHERE page_slug=?1"
            ))?
            .query_map([slug], row_claim)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if claims.is_empty() {
            return Ok(true);
        }
        for claim in claims {
            if claim.state == "active"
                && claim.confirmed_hash.as_deref() == Some(&claim.body_hash)
                && self.memory_validity(&claim)? == "current"
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn memory_page_background_current(
        &self,
        slug: &str,
        conversation: &str,
    ) -> Result<bool> {
        let registered: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM personal_memory_claims WHERE page_slug=?1)",
            [slug],
            |row| row.get(0),
        )?;
        if !registered {
            return Ok(true);
        }
        let claims = self.connection.prepare(&format!("SELECT {COLUMNS} FROM personal_memory_claims WHERE page_slug=?1 AND state='active' AND scope<>'reference'"))?.query_map([slug], row_claim)?.collect::<rusqlite::Result<Vec<_>>>()?;
        let main = self.get_conversation(conversation)?.is_some_and(|data| {
            data.assistant_mode == "personal_secretary"
                && data.wiki_page_slug.is_none()
                && data.goal_id.is_none()
        });
        for claim in claims {
            if (claim.conversation_id == conversation || (main && claim.scope == "personal"))
                && !claim.excluded
                && claim.confirmed_hash.as_deref() == Some(&claim.body_hash)
                && self.memory_validity(&claim)? == "current"
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn memory_message_suppressed(&self, id: &str) -> Result<bool> {
        if self.narrative_source_suppressed("message", id)? {
            return Ok(true);
        }
        let inspected: bool = self.connection.query_row("SELECT EXISTS(SELECT 1 FROM personal_memory_inspections i JOIN personal_memory_claims c ON c.id=i.claim_id WHERE i.input_id=?1 AND (c.excluded=1 OR c.state IN ('superseded','dismissed','deleted','conflicted')))",[id],|row|row.get(0))?;
        if inspected {
            return Ok(true);
        }
        let claims = self.connection.prepare(&format!("SELECT {COLUMNS} FROM personal_memory_claims WHERE excluded=1 OR state IN ('superseded','dismissed','deleted','conflicted')"))?.query_map([],row_claim)?.collect::<rusqlite::Result<Vec<_>>>()?;
        for claim in claims {
            for basis in claim.basis {
                if basis.kind == "message" && basis.id == id {
                    return Ok(true);
                }
                if basis.kind == "event" {
                    let linked: bool = self.connection.query_row("SELECT EXISTS(SELECT 1 FROM input_records WHERE message_id=?1 AND event_id=?2 UNION ALL SELECT 1 FROM chat_input_effects WHERE input_message_id=?1 AND event_id=?2)",params![id,basis.id],|row|row.get(0))?;
                    if linked {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    pub(crate) fn memory_source_suppressed(&self, kind: &str, id: &str) -> Result<bool> {
        if self.narrative_source_suppressed(kind, id)? {
            return Ok(true);
        }
        let inspected: bool = self.connection.query_row("SELECT EXISTS(SELECT 1 FROM personal_memory_inspections i JOIN personal_memory_claims c ON c.id=i.claim_id WHERE (c.excluded=1 OR c.state IN ('superseded','dismissed','deleted','conflicted')) AND ((?1='message' AND i.input_id=?2) OR (?1='event' AND (EXISTS(SELECT 1 FROM input_records r WHERE r.message_id=i.input_id AND r.event_id=?2) OR EXISTS(SELECT 1 FROM chat_input_effects e WHERE e.input_message_id=i.input_id AND e.event_id=?2)))))",params![kind,id],|row|row.get(0))?;
        if inspected {
            return Ok(true);
        }
        Ok(self.connection.query_row("SELECT EXISTS(SELECT 1 FROM personal_memory_claims c,json_each(c.basis_json) b WHERE (c.excluded=1 OR c.state IN ('superseded','dismissed','deleted','conflicted')) AND ((json_extract(b.value,'$.kind')=?1 AND json_extract(b.value,'$.id')=?2) OR (?1='event' AND json_extract(b.value,'$.kind')='message' AND (EXISTS(SELECT 1 FROM input_records i WHERE i.message_id=json_extract(b.value,'$.id') AND i.event_id=?2) OR EXISTS(SELECT 1 FROM chat_input_effects e WHERE e.input_message_id=json_extract(b.value,'$.id') AND e.event_id=?2)))))",params![kind,id],|row|row.get(0))?)
    }
}
