//! Replicate durable reading artifacts; runtime state and access permits stay local.
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TranslationRecord {
    pub id: String,
    pub source_text: String,
    pub target_locale: String,
    pub contract_version: i64,
    pub translated_text: String,
    pub created_at: String,
    pub glossary_json: String,
}
impl TranslationRecord {
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            matches!(self.contract_version, 1 | 2 | 3)
                && crate::storage::prompts::normalize(&self.target_locale)
                    .is_ok_and(|locale| locale == self.target_locale),
            "sync_translation_contract_invalid"
        );
        let glossary: Vec<serde_json::Value> = serde_json::from_str(&self.glossary_json)?;
        ensure!(
            glossary.len() <= 12 && self.glossary_json.len() <= 8192,
            "sync_translation_glossary_invalid"
        );
        let mut terms = std::collections::BTreeMap::<String, String>::new();
        for term in &glossary {
            let source = term["source"]
                .as_str()
                .context("sync_translation_glossary_invalid")?;
            let target = term["target"]
                .as_str()
                .context("sync_translation_glossary_invalid")?;
            ensure!(
                !source.is_empty()
                    && source.len() <= 64
                    && !target.is_empty()
                    && target.chars().count() <= 30
                    && terms.insert(source.into(), target.into()).is_none(),
                "sync_translation_glossary_invalid"
            );
        }
        let bytes = if self.contract_version == 3 {
            serde_json::to_vec(&(
                self.contract_version,
                &self.target_locale,
                &self.source_text,
                &self.glossary_json,
            ))?
        } else {
            serde_json::to_vec(&(
                self.contract_version,
                &self.target_locale,
                &self.source_text,
            ))?
        };
        let expected = hash(&bytes);
        ensure!(
            self.id == expected
                && !self.source_text.trim().is_empty()
                && !self.translated_text.trim().is_empty(),
            "sync_translation_identity_invalid"
        );
        Ok(())
    }
}
pub(crate) fn validate_memory(id: &str, document: &str) -> Result<()> {
    ensure!(document.len() <= 8 * 1024 * 1024, "sync_memory_too_large");
    if id == "document:personal" {
        return serde_json::from_str::<crate::storage::narrative_memory::Document>(document)?.validate();
    }
    let v: Value = serde_json::from_str(document)?;
    if let Some(key) = id.strip_prefix("policy:") {
        ensure!(
            matches!(
                key,
                "compact_index" | "reviews_paused" | "blocked:semantic" | "blocked:procedural"
            ) && v["key"] == key
                && matches!(v["value"].as_str(), Some("true" | "false")),
            "sync_memory_policy_invalid"
        );
    } else {
        let claim = id
            .strip_prefix("claim:")
            .context("sync_memory_id_invalid")?;
        validate_id(claim)?;
        ensure!(
            v["claim"]["id"] == claim && v["links"].is_array() && v["decisions"].is_array(),
            "sync_memory_document_invalid"
        );
        let c = &v["claim"];
        ensure!(
            matches!(c["kind"].as_str(), Some("semantic" | "procedural"))
                && matches!(
                    c["state"].as_str(),
                    Some(
                        "pending"
                            | "active"
                            | "superseded"
                            | "conflicted"
                            | "dismissed"
                            | "deleted"
                    )
                )
                && matches!(
                    c["scope"].as_str(),
                    Some("reference" | "conversation" | "personal")
                )
                && matches!(
                    c["support"].as_str(),
                    Some("unassessed" | "supported" | "contradicted" | "insufficient")
                )
                && matches!(c["salience"].as_str(), Some("low" | "normal" | "high"))
                && c["version"].as_i64().is_some_and(|v| v > 0 && v < i64::MAX)
                && ["pinned", "excluded"]
                    .iter()
                    .all(|k| matches!(c[*k].as_i64(), Some(0 | 1))),
            "sync_memory_claim_invalid"
        );
        for field in ["valid_from", "valid_until"] {
            if let Some(date) = c[field].as_str() {
                chrono::DateTime::parse_from_rfc3339(date)?;
            }
        }

        if let Some(content) = c["content"].as_str() {
            ensure!(
                super::hash(content.as_bytes()) == c["body_hash"].as_str().unwrap_or(""),
                "sync_memory_body_mismatch"
            );
        }
        let _: Vec<crate::storage::personal_memory::Basis> = serde_json::from_str(
            c["basis_json"]
                .as_str()
                .context("sync_memory_basis_missing")?,
        )?;
        if c["state"] == "active" {
            ensure!(
                c["confirmed_hash"] == c["body_hash"],
                "sync_memory_confirmation_missing"
            );
        }
        ensure!(
            v["links"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["claim_id"] == claim)
                && v["decisions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|r| r["claim_id"] == claim),
            "sync_memory_link_mismatch"
        );
    }
    Ok(())
}
pub(super) fn memory_summary(document: &str) -> Result<String> {
    let v: Value = serde_json::from_str(document)?;
    if v["paragraphs"].is_array() {
        return Ok(serde_json::from_value::<crate::storage::narrative_memory::Document>(v)?.text());
    }
    if v["claim"].is_object() {
        let c = &v["claim"];
        Ok(format!(
            "{}\n{}",
            c["content"]
                .as_str()
                .or(c["subject"].as_str())
                .unwrap_or(""),
            serde_json::json!({"state":c["state"],"scope":c["scope"],"excluded":c["excluded"],"pinned":c["pinned"],"salience":c["salience"],"valid_from":c["valid_from"],"valid_until":c["valid_until"],"goal_links":v["links"]})
        ))
    } else {
        Ok(format!(
            "{} = {}",
            v["key"].as_str().unwrap_or(""),
            v["value"].as_str().unwrap_or("")
        ))
    }
}
impl Store {
    pub(crate) fn sync_memory_document(&self, id: &str) -> Result<Option<String>> {
        if id == "document:personal" {
            return Ok(self.connection.query_row("SELECT document FROM personal_memory_document WHERE id='personal'", [], |r|r.get(0)).optional()?);
        }
        if let Some(key) = id.strip_prefix("policy:") {
            Ok(self.connection.query_row("SELECT json_object('key',key,'value',value) FROM personal_memory_policy WHERE key=?1",[key],|r|r.get(0)).optional()?)
        } else {
            Ok(self
                .connection
                .query_row(
                    CLAIM_QUERY,
                    [id.strip_prefix("claim:")
                        .context("sync_memory_id_invalid")?],
                    |r| r.get(0),
                )
                .optional()?)
        }
    }
    pub(crate) fn flush_reading_artifact_sync(&self) -> Result<()> {
        if self.sync_identity()?.is_none() {
            return Ok(());
        }
        let tx = self.begin_write_transaction()?;
        let ids = self
            .connection
            .prepare("SELECT id FROM memory_sync_dirty ORDER BY id LIMIT 32")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for id in ids {
            if let Some(document) = self.sync_memory_document(&id)? {
                let base_revision = self.sync_object_head("personal_memory", &id)?.map(|h| h.0);
                if let Some(op) =
                    self.append_sync_mutation(SyncMutation::PersonalMemoryChanged {
                        id: id.clone(),
                        document,
                        base_revision,
                    })?
                {
                    self.sync_set_head("personal_memory", &id, &op, false)?;
                }
            }
            self.connection
                .execute("DELETE FROM memory_sync_dirty WHERE id=?1", [id])?;
        }
        let ids = self
            .connection
            .prepare("SELECT id FROM translation_sync_dirty ORDER BY id LIMIT 16")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for id in ids {
            let artifact=self.connection.query_row("SELECT id,source_text,target_locale,contract_version,translated_text,created_at,glossary_json FROM translation_artifacts WHERE id=?1 AND translated_text IS NOT NULL",[&id],|r| Ok(TranslationRecord{id:r.get(0)?,source_text:r.get(1)?,target_locale:r.get(2)?,contract_version:r.get(3)?,translated_text:r.get(4)?,created_at:r.get(5)?,glossary_json:r.get(6)?})).optional()?;
            if let Some(artifact) = artifact {
                self.append_sync_mutation(SyncMutation::TranslationCompleted { artifact })?;
            }
            self.connection
                .execute("DELETE FROM translation_sync_dirty WHERE id=?1", [id])?;
        }
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(())
    }
    pub(crate) fn write_sync_memory(&self, id: &str, document: &str) -> Result<()> {
        validate_memory(id, document)?;
        if id == "document:personal" {
            self.connection.execute("INSERT INTO personal_memory_document(id,document) VALUES('personal',?1) ON CONFLICT(id) DO UPDATE SET document=excluded.document", [document])?;
            self.connection.execute("DELETE FROM memory_sync_dirty WHERE id=?1", [id])?;
            return Ok(());
        }
        let v: Value = serde_json::from_str(document)?;
        if let Some(key) = id.strip_prefix("policy:") {
            self.connection.execute("INSERT INTO personal_memory_policy(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![key,v["value"].as_str()])?;
        } else {
            let prior = self.memory_claim(id.strip_prefix("claim:").unwrap())?;
            self.connection.execute(CLAIM_UPSERT, [document])?;
            // A reviewed choice from another branch must invalidate already displayed local edit versions.
            if let Some(prior) = prior {
                let incoming = v["claim"]["version"].as_i64().unwrap();
                if incoming <= prior.version {
                    self.connection.execute(
                        "UPDATE personal_memory_claims SET version=?2 WHERE id=?1",
                        params![
                            prior.id,
                            prior
                                .version
                                .checked_add(1)
                                .context("sync_memory_version_exhausted")?
                        ],
                    )?;
                }
            }

            let claim = id.strip_prefix("claim:").unwrap();
            self.connection.execute(
                "DELETE FROM personal_memory_goal_links WHERE claim_id=?1",
                [claim],
            )?;
            for link in v["links"].as_array().unwrap() {
                self.connection.execute("INSERT INTO personal_memory_goal_links(claim_id,goal_id,reason,created_at) VALUES(?1,?2,?3,?4)",params![claim,link["goal_id"].as_str(),link["reason"].as_str(),link["created_at"].as_str()])?;
            }
            for d in v["decisions"].as_array().unwrap() {
                let existing:Option<String>=self.connection.query_row("SELECT json_object('id',id,'claim_id',claim_id,'conversation_id',conversation_id,'operation',operation,'expected_version',expected_version,'args_json',args_json,'created_at',created_at) FROM personal_memory_decisions WHERE id=?1",[d["id"].as_str()],|r|r.get(0)).optional()?;
                if let Some(existing) = existing {
                    ensure!(
                        serde_json::from_str::<Value>(&existing)? == *d,
                        "sync_memory_decision_changed"
                    );
                    continue;
                }
                self.connection.execute("INSERT INTO personal_memory_decisions(id,claim_id,conversation_id,operation,expected_version,args_json,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7)",params![d["id"].as_str(),claim,d["conversation_id"].as_str(),d["operation"].as_str(),d["expected_version"].as_i64(),d["args_json"].as_str(),d["created_at"].as_str()])?;
            }
        }
        self.connection
            .execute("DELETE FROM memory_sync_dirty WHERE id=?1", [id])?;
        Ok(())
    }
    pub(super) fn apply_sync_memory(
        &self,
        op: &SyncOperation,
        id: &str,
        document: &str,
        base: &Option<String>,
    ) -> Result<Apply> {
        // Freeze pending local edits before comparing heads, including edits made offline.
        loop {
            self.flush_reading_artifact_sync()?;
            let pending: bool = self.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM memory_sync_dirty WHERE id=?1)",
                [id],
                |r| r.get(0),
            )?;
            if !pending {
                break;
            }
        }
        let head = self.sync_object_head("personal_memory", id)?;
        if head.as_ref().map(|h| h.0.as_str()) != base.as_deref() {
            if let Some(base) = base {
                let known:bool=self.connection.query_row("SELECT EXISTS(SELECT 1 FROM sync_known_revisions WHERE object_kind='personal_memory' AND object_id=?1 AND revision_id=?2 UNION ALL SELECT 1 FROM sync_operations WHERE op_id=?2)",params![id,base],|r|r.get(0))?;
                if !known {
                    return Ok(Apply::Waiting);
                }
            }
            return Ok(Apply::Conflict {
                kind: "personal_memory",
                id: id.into(),
                revision: head.map(|h| h.0),
                reason: "base_revision_changed",
            });
        }
        let v: Value = serde_json::from_str(document)?;
        for link in v["links"].as_array().into_iter().flatten() {
            let present: bool = self.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM goals WHERE id=?1)",
                [link["goal_id"].as_str()],
                |r| r.get(0),
            )?;
            if !present {
                return Ok(Apply::Waiting);
            }
        }
        self.write_sync_memory(id, document)?;
        self.sync_set_head("personal_memory", id, &op.op_id, false)?;
        Ok(Apply::Applied)
    }
    pub(super) fn apply_sync_translation(&self, a: &TranslationRecord) -> Result<Apply> {
        a.validate()?;
        // First completed result is stable; in-flight local responses are preserved but cannot replace it.
        self.connection.execute("INSERT INTO translation_artifacts(id,source_text,target_locale,contract_version,translated_text,created_at,glossary_json) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET translated_text=excluded.translated_text,lease_owner=NULL,lease_until=NULL WHERE translation_artifacts.translated_text IS NULL",params![a.id,a.source_text,a.target_locale,a.contract_version,a.translated_text,a.created_at,a.glossary_json])?;
        self.connection
            .execute("DELETE FROM translation_sync_dirty WHERE id=?1", [&a.id])?;
        Ok(Apply::Applied)
    }
}
const CLAIM_QUERY: &str = "SELECT json_object('claim',json(json_object('id',c.id,'page_slug',c.page_slug,'body_hash',c.body_hash,'kind',c.kind,'subject',c.subject,'predicate',c.predicate,'state',c.state,'scope',c.scope,'conversation_id',c.conversation_id,'version',c.version,'confirmed_hash',c.confirmed_hash,'support',c.support,'valid_from',c.valid_from,'valid_until',c.valid_until,'superseded_by',c.superseded_by,'basis_json',c.basis_json,'updated_at',c.updated_at,'review_after',c.review_after,'pinned',c.pinned,'excluded',c.excluded,'salience',c.salience,'content',c.content,'validity_proposal_json',c.validity_proposal_json,'validity_goal_id',c.validity_goal_id)),'links',json((SELECT json_group_array(json_object('claim_id',claim_id,'goal_id',goal_id,'reason',reason,'created_at',created_at)) FROM personal_memory_goal_links WHERE claim_id=c.id)),'decisions',json((SELECT json_group_array(json_object('id',id,'claim_id',claim_id,'conversation_id',conversation_id,'operation',operation,'expected_version',expected_version,'args_json',args_json,'created_at',created_at)) FROM personal_memory_decisions WHERE claim_id=c.id))) FROM personal_memory_claims c WHERE c.id=?1";
const CLAIM_UPSERT: &str = "INSERT INTO personal_memory_claims(id,page_slug,body_hash,kind,subject,predicate,state,scope,conversation_id,version,confirmed_hash,support,valid_from,valid_until,superseded_by,basis_json,updated_at,review_after,pinned,excluded,salience,content,validity_proposal_json,validity_goal_id) SELECT json_extract(?1,'$.claim.id'),json_extract(?1,'$.claim.page_slug'),json_extract(?1,'$.claim.body_hash'),json_extract(?1,'$.claim.kind'),json_extract(?1,'$.claim.subject'),json_extract(?1,'$.claim.predicate'),json_extract(?1,'$.claim.state'),json_extract(?1,'$.claim.scope'),json_extract(?1,'$.claim.conversation_id'),json_extract(?1,'$.claim.version'),json_extract(?1,'$.claim.confirmed_hash'),json_extract(?1,'$.claim.support'),json_extract(?1,'$.claim.valid_from'),json_extract(?1,'$.claim.valid_until'),json_extract(?1,'$.claim.superseded_by'),json_extract(?1,'$.claim.basis_json'),json_extract(?1,'$.claim.updated_at'),json_extract(?1,'$.claim.review_after'),json_extract(?1,'$.claim.pinned'),json_extract(?1,'$.claim.excluded'),json_extract(?1,'$.claim.salience'),json_extract(?1,'$.claim.content'),json_extract(?1,'$.claim.validity_proposal_json'),json_extract(?1,'$.claim.validity_goal_id') ON CONFLICT(id) DO UPDATE SET page_slug=excluded.page_slug,body_hash=excluded.body_hash,kind=excluded.kind,subject=excluded.subject,predicate=excluded.predicate,state=excluded.state,scope=excluded.scope,conversation_id=excluded.conversation_id,version=excluded.version,confirmed_hash=excluded.confirmed_hash,support=excluded.support,valid_from=excluded.valid_from,valid_until=excluded.valid_until,superseded_by=excluded.superseded_by,basis_json=excluded.basis_json,updated_at=excluded.updated_at,review_after=excluded.review_after,pinned=excluded.pinned,excluded=excluded.excluded,salience=excluded.salience,content=excluded.content,validity_proposal_json=excluded.validity_proposal_json,validity_goal_id=excluded.validity_goal_id";
