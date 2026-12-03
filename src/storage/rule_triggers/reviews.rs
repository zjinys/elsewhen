//! Bind a relationship review and its optional reply to immutable page evidence.
use super::chat_shadow::required_rules;
use crate::storage::{Store, knowledge::content_hash};
use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

#[derive(Debug, PartialEq)]
pub(crate) struct RuleReview {
    pub answer_id: String,
    pub conversation: String,
    pub input_id: String,
    pub input: String,
    pub exhaustive: bool,
    pub proposed_actions: Option<String>,
    pub rule_count: usize,
    pub stale: bool,
    pub gaps: Vec<String>,
    pub findings: Vec<Value>,
}

impl Store {
    pub(crate) fn next_rule_review(&self) -> Result<Option<(RuleReview, String)>> {
        let tx = self.begin_write_transaction()?;
        let token = uuid::Uuid::new_v4().to_string();
        let id:Option<String>=self.connection.query_row(
            "UPDATE chat_rule_reviews SET lease=?1,lease_until=datetime('now','+5 minutes')
             WHERE answer_id=(SELECT t.answer_id FROM chat_rule_reviews t JOIN messages a ON a.id=t.answer_id
             WHERE t.status='pending' AND (t.lease IS NULL OR julianday(t.lease_until)<=julianday('now'))
             AND NOT EXISTS(SELECT 1 FROM chat_runs c WHERE c.conversation_id=a.conversation_id AND c.status IN ('preparing','running','cancelling'))
             AND NOT EXISTS(SELECT 1 FROM chat_rule_hits h JOIN rules r ON r.id=h.rule_id
                WHERE h.answer_message_id=t.answer_id AND h.status='pending' AND r.status='active'
                AND r.content=h.rule_body AND r.updated_at IS h.rule_revision)
             ORDER BY t.rowid LIMIT 1) RETURNING answer_id",[&token],|r|r.get(0)).optional()?;
        let review = id.map(|id| self.read_rule_review(&id)).transpose()?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(review.map(|r| (r, token)))
    }

    fn read_rule_review(&self, id: &str) -> Result<RuleReview> {
        let (mut review,answer,input_hash,answer_hash,ids):(RuleReview,String,String,String,String)=self.connection.query_row(
            "SELECT a.conversation_id,i.id,i.content,t.exhaustive,a.content,t.input_hash,t.answer_hash,t.rule_ids,t.proposed_actions
             FROM chat_rule_reviews t JOIN message_response_links l ON l.message_id=t.answer_id AND l.input_message_id=t.input_id
             JOIN messages i ON i.id=t.input_id JOIN messages a ON a.id=t.answer_id WHERE t.answer_id=?1",
            [id],|r|Ok((RuleReview{answer_id:id.into(),conversation:r.get(0)?,input_id:r.get(1)?,input:r.get(2)?,exhaustive:r.get(3)?,proposed_actions:r.get(8)?,rule_count:0,stale:false,gaps:vec![],findings:vec![]},r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?)))?;
        let ids: Vec<String> = serde_json::from_str(&ids)?;
        review.rule_count = ids.len();
        let changed:bool=self.connection.query_row("SELECT EXISTS(SELECT 1 FROM chat_rule_hits h LEFT JOIN rules r ON r.id=h.rule_id
            WHERE h.answer_message_id=?1 AND (r.id IS NULL OR r.status<>'active' OR r.content<>h.rule_body OR r.updated_at IS NOT h.rule_revision))
            OR (SELECT count(*) FROM chat_rule_hits WHERE answer_message_id=?1)<>?2",params![id,i64::try_from(ids.len())?],|r|r.get(0))?;
        review.stale = changed
            || content_hash(&review.input) != input_hash
            || content_hash(&answer) != answer_hash
            || required_rules(&self.connection, &review.input, review.exhaustive)? != ids;
        let action_changed:bool=self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM chat_action_rule_checks c JOIN pending_actions p ON p.id=c.action_id
             WHERE c.answer_id=?1 AND (c.action<>p.action OR c.args_json<>p.args_json))",[id],|r|r.get(0))?;
        review.stale |= action_changed;
        if review.stale {
            return Ok(review);
        }
        let answer_len = i64::try_from(if let Some(actions) = &review.proposed_actions {
            actions.chars().count()
        } else if review.exhaustive {
            review.input.chars().count()
        } else {
            answer.chars().count()
        })?;
        let mut coverage = self.connection.prepare(
            "SELECT h.rule_id,h.status,h.read_chars,length(h.rule_body),
             min(e.answer_end_char),count(e.hit_id),sum(e.applicable AND e.finding_json IS NULL)
             FROM chat_rule_hits h LEFT JOIN chat_rule_page_evidence e ON e.hit_id=h.id
             WHERE h.answer_message_id=?1 GROUP BY h.id ORDER BY h.rowid",
        )?;
        let rows = coverage.query_map([id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, Option<i64>>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, Option<i64>>(6)?,
            ))
        })?;
        for row in rows {
            let (rule, status, read, total, answer_end, pages, unresolved) = row?;
            if status == "gap" || read < total || pages == 0 {
                review.gaps.push(format!("{rule} [{read}..{total}]"));
            } else if answer_end.unwrap_or(0) < answer_len {
                review.gaps.push(format!(
                    "{rule} × reply [{}..{answer_len}]",
                    answer_end.unwrap_or(0)
                ));
            } else if unresolved.unwrap_or(0) > 0 {
                review.gaps.push(format!("{rule} × reply [?]"));
            }
        }
        let mut evidence=self.connection.prepare(
            "SELECT h.rule_id,h.rule_revision,e.start_char,e.finding_json,
                substr(r.content,1+json_extract(e.finding_json,'$.rule.start'),
                   json_extract(e.finding_json,'$.rule.end')-json_extract(e.finding_json,'$.rule.start')),
                substr(COALESCE(t.proposed_actions,CASE WHEN t.exhaustive THEN i.content ELSE a.content END),1+json_extract(e.finding_json,'$.answer.start'),
                   json_extract(e.finding_json,'$.answer.end')-json_extract(e.finding_json,'$.answer.start'))
             FROM chat_rule_hits h JOIN rules r ON r.id=h.rule_id JOIN chat_rule_page_evidence e ON e.hit_id=h.id
             JOIN messages a ON a.id=h.answer_message_id JOIN chat_rule_reviews t ON t.answer_id=a.id
             JOIN messages i ON i.id=t.input_id WHERE a.id=?1 AND e.finding_json IS NOT NULL ORDER BY h.rowid,e.start_char")?;
        let rows = evidence.query_map([id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        for row in rows {
            let (rule, revision, start, data, rule_quote, answer_quote) = row?;
            let finding: Value = serde_json::from_str(&data)?;
            if finding["rule"]["quote"] != rule_quote || finding["answer"]["quote"] != answer_quote
            {
                review.stale = true;
                break;
            }
            review.findings.push(
                json!({"rule_id":rule,"revision":revision,"page_start":start,"finding":finding}),
            );
        }
        Ok(review)
    }

    pub(crate) fn validate_action_rule_check(
        &self,
        proposal: &crate::storage::approvals::ChatProposal,
    ) -> Result<()> {
        if proposal.kind != "action" {
            return Ok(());
        }
        let gate:Option<(Option<String>,Option<String>,String,String,i64)>=self.connection.query_row(
            "SELECT c.answer_id,t.status,p.action,p.args_json,p.review_version FROM chat_action_rule_checks c
             JOIN pending_actions p ON p.id=c.action_id LEFT JOIN chat_rule_reviews t ON t.answer_id=c.answer_id
             WHERE c.action_id=?1",[&proposal.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional()?;
        if let Some((answer, status, action, args, version)) = gate {
            ensure!(
                status.as_deref() == Some("confirmed"),
                "操作的规则核验尚未通过（{}）",
                status.as_deref().unwrap_or("pending")
            );
            ensure!(
                version == proposal.version
                    && action == proposal.action
                    && args == proposal.args_json,
                "待审操作版本已变化"
            );
            let review = self.read_rule_review(&answer.unwrap())?;
            ensure!(
                review.proposed_actions.is_some() && !review.stale && review.gaps.is_empty(),
                "操作依据或必查规则已经变化，请重新草拟"
            );
        }
        Ok(())
    }

    pub(crate) fn finish_rule_review(
        &self,
        review: &RuleReview,
        token: &str,
        status: &str,
        detail: &str,
        reply: Option<&str>,
    ) -> Result<bool> {
        ensure!(
            matches!(status, "confirmed" | "correction" | "gap" | "stale"),
            "invalid rule review"
        );
        let tx = self.begin_write_transaction()?;
        let owned:bool=self.connection.query_row("SELECT EXISTS(SELECT 1 FROM chat_rule_reviews
            WHERE answer_id=?1 AND status='pending' AND lease=?2 AND julianday(lease_until)>julianday('now'))",
            params![review.answer_id,token],|r|r.get(0))?;
        if !owned {
            return Ok(false);
        }
        let busy:bool=self.connection.query_row("SELECT EXISTS(SELECT 1 FROM chat_runs WHERE conversation_id=?1 AND status IN ('preparing','running','cancelling'))",[&review.conversation],|r|r.get(0))?;
        if busy || self.read_rule_review(&review.answer_id)? != *review {
            self.connection.execute(
                "UPDATE chat_rule_reviews SET lease=NULL,lease_until=NULL WHERE answer_id=?1",
                [&review.answer_id],
            )?;
            if let Some(tx) = tx {
                tx.commit()?;
            }
            return Ok(false);
        }
        let message = reply
            .map(|s| {
                self.insert_message_with_kind(
                    &review.conversation,
                    "assistant",
                    s,
                    None,
                    Some(&review.input_id),
                    "background_result",
                    Some(&review.answer_id),
                )
            })
            .transpose()?;
        self.connection.execute("UPDATE chat_rule_reviews SET status=?2,detail=?3,response_id=?4,lease=NULL,lease_until=NULL WHERE answer_id=?1",
            params![review.answer_id,status,detail,message])?;
        self.connection.execute("UPDATE pending_actions SET review_version=review_version+1 WHERE status='pending' AND id IN
            (SELECT action_id FROM chat_action_rule_checks WHERE answer_id=?1)",[&review.answer_id])?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(true)
    }
}
