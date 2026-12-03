//! 对话规则的预筛、版本绑定和逐页核验记录。

use super::{RULE_TRIGGER_MODE_OFF, rule_trigger_mode};
use crate::storage::Store;
use anyhow::Result;
use rusqlite::{Connection, params};
use uuid::Uuid;

/// 一次聊天命中记录。
pub struct ChatRuleHitView {
    pub id: String,
    pub rule_id: String,
    pub rule_content: String,
    pub conversation_id: String,
    pub input_message_id: String,
    pub status: String,
    pub confidence: Option<f64>,
    pub created_at: String,
}

/// Explicit compliance questions require checking the entire active collection.
pub(crate) fn requests_rule_verification(query: &str) -> bool {
    let query = query.to_lowercase();
    let mentions_rules = ["规则", "规定", "约定", "rule", "policy", "policies"]
        .iter()
        .any(|term| query.contains(term));
    mentions_rules
        && [
            "检查",
            "符合",
            "核验",
            "核对",
            "确认",
            "违反",
            "合规",
            "check",
            "comply",
            "compliance",
            "verify",
            "consistent",
            "violate",
        ]
        .iter()
        .any(|term| query.contains(term))
}

pub(super) fn required_rules(
    conn: &Connection,
    text: &str,
    exhaustive: bool,
) -> Result<Vec<String>> {
    let query = text
        .trim()
        .trim_end_matches(['?', '？', '.', '。', '！', '!'])
        .trim()
        .to_lowercase();
    if !exhaustive
        && matches!(
            query.as_str(),
            "" | "你好"
                | "您好"
                | "早上好"
                | "晚安"
                | "谢谢"
                | "谢谢你"
                | "收到"
                | "你是谁"
                | "你是什么模型"
                | "hi"
                | "hello"
                | "thanks"
                | "thank you"
                | "who are you"
                | "what model are you"
        )
    {
        return Ok(Vec::new());
    }
    let terms = crate::knowledge::query_terms(&query);
    let mut statement = conn.prepare(
        "SELECT id,check_scope='always',trigger_keywords,essence FROM rules
         WHERE status='active' ORDER BY (check_scope='always') DESC,created_at,id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, bool>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })?;
    let mut selected = Vec::new();
    for row in rows {
        let (id, always, keywords, essence) = row?;
        let keywords = keywords
            .and_then(|v| serde_json::from_str::<Vec<String>>(&v).ok())
            .unwrap_or_default();
        let matched = keywords
            .iter()
            .map(|term| term.trim().to_lowercase())
            .any(|term| !term.is_empty() && query.contains(&term))
            || essence.is_some_and(|v| {
                let tag = v.to_lowercase();
                terms.iter().any(|term| tag.contains(term))
            });
        if exhaustive || always || matched {
            selected.push((!always, !matched, id));
        }
    }
    selected.sort_by_key(|(contextual, unmatched, _)| (*contextual, *unmatched));
    Ok(selected.into_iter().map(|(_, _, id)| id).collect())
}

/// 主回复完成后调用：对当轮用户消息做确定性预筛，命中落 pending。
/// mode=off 或无触发规则零成本返回。
/// 失败返回给首答提交事务，重试时仍绑定原输入。
pub(crate) fn screen_chat_message_on(
    conn: &Connection,
    conversation_id: &str,
    input_message_id: &str,
    raw_text: &str,
    answer: Option<&str>,
    run: Option<&str>,
) -> Result<()> {
    let actions:Option<String>=conn.query_row("SELECT CASE WHEN count(*)>0 THEN json_group_array(json_object('id',action_id,'action',action,'arguments',args_json)) END FROM
        (SELECT action_id,action,args_json FROM chat_action_rule_checks WHERE run_id=?1 ORDER BY action_id)",[run],|r|r.get(0))?;
    if let Some(answer_id) = answer {
        let known: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM chat_rule_reviews WHERE answer_id=?1)",
            [answer_id],
            |r| r.get(0),
        )?;
        if known {
            return Ok(());
        }
        conn.execute("UPDATE chat_rule_reviews SET status='stale',detail='superseded',lease=NULL,lease_until=NULL
            WHERE input_id=?1 AND answer_id<>?2 AND status<>'stale'",params![input_message_id,answer_id])?;
    }
    let exhaustive = requests_rule_verification(raw_text) || actions.is_some();
    if !exhaustive && rule_trigger_mode(conn)? == RULE_TRIGGER_MODE_OFF {
        return Ok(());
    }
    let matched = required_rules(conn, raw_text, exhaustive)?;
    if matched.is_empty() && !exhaustive {
        return Ok(());
    }
    let now = chrono::Utc::now().to_rfc3339();
    if let Some(answer_id) = answer {
        let (input,body):(String,String)=conn.query_row(
            "SELECT m.content,a.content FROM messages a JOIN message_response_links l ON l.message_id=a.id
             JOIN messages m ON m.id=l.input_message_id WHERE a.id=?1 AND m.id=?2 AND a.conversation_id=?3",
            params![answer_id,input_message_id,conversation_id],|row|Ok((row.get(0)?,row.get(1)?)))?;
        anyhow::ensure!(input == raw_text, "规则校验的输入依据已变化");
        let inserted=conn.execute("INSERT INTO chat_rule_reviews(answer_id,input_id,answer_hash,input_hash,rule_ids,exhaustive,proposed_actions)
            VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(answer_id) DO NOTHING",
            params![answer_id,input_message_id,crate::storage::knowledge::content_hash(&body),crate::storage::knowledge::content_hash(&input),serde_json::to_string(&matched)?,exhaustive,actions])?;
        if inserted == 0 {
            return Ok(());
        }
        conn.execute(
            "UPDATE chat_action_rule_checks SET answer_id=?2 WHERE run_id=?1",
            params![run, answer_id],
        )?;
    }
    for rule_id in matched {
        conn.execute(
            "INSERT INTO chat_rule_hits
                 (id,rule_id,conversation_id,input_message_id,status,created_at,updated_at,answer_message_id,rule_body,rule_revision)
                 SELECT ?1,id,?3,?4,'pending',?5,?5,?6,content,updated_at FROM rules WHERE id=?2 AND status='active'
                 ON CONFLICT DO NOTHING",
            params![
                Uuid::new_v4().to_string(),
                rule_id,
                conversation_id,
                input_message_id,
                now,answer
            ],
        )?;
    }
    Ok(())
}

/// 后台判定用的待处理命中（按规则与消息联查原文）。
pub(crate) struct PendingChatHit {
    pub id: String,
    pub rule_id: String,
    pub rule_content: String,
    pub conversation_id: String,
    pub message_text: String,
    pub first_answer: Option<String>,
    pub exhaustive: bool,
    pub proposed_actions: Option<String>,
    pub read_chars: usize,
    pub lease: Option<String>,
}

impl PendingChatHit {
    pub(crate) fn review_target(&self) -> Option<&str> {
        if let Some(actions) = &self.proposed_actions {
            Some(actions)
        } else if self.exhaustive {
            Some(&self.message_text)
        } else {
            self.first_answer.as_deref()
        }
    }
}

/// 取一批 pending 命中用于 LLM 判定（最旧优先，封顶防单轮过载）。
pub(crate) fn pending_chat_hits(conn: &Connection, limit: i64) -> Result<Vec<PendingChatHit>> {
    let mut statement = conn.prepare(
        "SELECT h.id, h.rule_id, h.rule_body, h.conversation_id, m.content, a.content, h.read_chars,COALESCE(t.exhaustive,0),t.proposed_actions
         FROM chat_rule_hits h
         JOIN rules r ON r.id = h.rule_id
         JOIN messages m ON m.id = h.input_message_id
         LEFT JOIN message_response_links link ON link.message_id=h.answer_message_id AND link.input_message_id=h.input_message_id
         LEFT JOIN messages a ON a.id=link.message_id AND a.conversation_id=h.conversation_id AND a.role='assistant'
         LEFT JOIN chat_rule_reviews t ON t.answer_id=a.id
         WHERE h.status = 'pending' AND (h.retry_after IS NULL OR julianday(h.retry_after)<=julianday('now')) AND (h.lease IS NULL OR julianday(h.lease_until)<=julianday('now'))
         AND NOT EXISTS(SELECT 1 FROM chat_rule_reviews t WHERE t.answer_id=h.answer_message_id AND t.status<>'pending')
         AND (h.answer_message_id IS NULL OR a.id IS NOT NULL) AND r.status='active' AND r.content=h.rule_body AND r.updated_at IS h.rule_revision
         ORDER BY h.created_at, h.rowid
         LIMIT ?1",
    )?;
    let rows = statement.query_map([limit], |row| {
        Ok(PendingChatHit {
            id: row.get(0)?,
            rule_id: row.get(1)?,
            rule_content: row.get(2)?,
            conversation_id: row.get(3)?,
            message_text: row.get(4)?,
            first_answer: row.get(5)?,
            exhaustive: row.get(7)?,
            proposed_actions: row.get(8)?,
            read_chars: row.get::<_, u32>(6)? as usize,
            lease: None,
        })
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

/// 回填判定结果（幂等：只动 pending 行，重放不改写已定状态）。
pub(crate) fn resolve_chat_hit_on(
    conn: &Connection,
    hit_id: &str,
    applicable: bool,
    confidence: Option<f64>,
) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE chat_rule_hits
         SET status = CASE WHEN ?2 = 1 THEN 'applicable' ELSE 'excluded' END,
             confidence = ?3, updated_at = ?4
         WHERE id = ?1 AND status = 'pending' AND EXISTS(SELECT 1 FROM rules r WHERE r.id=chat_rule_hits.rule_id AND r.status='active' AND r.content=chat_rule_hits.rule_body AND r.updated_at IS chat_rule_hits.rule_revision)",
        params![
            hit_id,
            applicable as i64,
            confidence,
            chrono::Utc::now().to_rfc3339()
        ],
    )?;
    Ok(changed == 1)
}

impl Store {
    /// 对话影子校验预筛（首答提交事务中执行）。
    pub(crate) fn screen_chat_message(
        &self,
        conversation_id: &str,
        input_message_id: &str,
        raw_text: &str,
        answer: Option<&str>,
    ) -> Result<()> {
        screen_chat_message_on(
            &self.connection,
            conversation_id,
            input_message_id,
            raw_text,
            answer,
            None,
        )
    }

    /// 后台判定用的待处理影子命中。
    pub(crate) fn pending_chat_hits(&self, limit: i64) -> Result<Vec<PendingChatHit>> {
        pending_chat_hits(&self.connection, limit)
    }

    pub(crate) fn claim_rule_page(&self, hit: &mut PendingChatHit) -> Result<bool> {
        let token = Uuid::new_v4().to_string();
        let changed=self.connection.execute("UPDATE chat_rule_hits SET lease=?3,lease_until=datetime('now','+5 minutes')
            WHERE id=?1 AND status='pending' AND read_chars=?2 AND (lease IS NULL OR julianday(lease_until)<=julianday('now'))",
            params![hit.id,i64::try_from(hit.read_chars)?,token])?;
        hit.lease = Some(token);
        Ok(changed == 1)
    }

    pub(crate) fn release_rule_page(
        &self,
        hit: &PendingChatHit,
        error: &str,
        gap: bool,
    ) -> Result<()> {
        self.connection.execute(
            "UPDATE chat_rule_hits SET error=?3,lease=NULL,lease_until=NULL,
            status=CASE WHEN ?4 OR page_failures>=2 THEN 'gap' ELSE status END,updated_at=?5,
            retry_after=datetime('now','+30 seconds'),page_failures=page_failures+1
            WHERE id=?1 AND lease=?2 AND status='pending'",
            params![
                hit.id,
                hit.lease,
                error,
                gap,
                chrono::Utc::now().to_rfc3339()
            ],
        )?;
        Ok(())
    }

    pub(crate) fn prior_rule_findings(&self, hit_id: &str) -> Result<Vec<serde_json::Value>> {
        let mut query = self.connection.prepare(
            "SELECT e.hit_id,h.rule_id,h.rule_revision,e.start_char,e.finding_json
             FROM chat_rule_hits current
             JOIN chat_rule_hits h ON h.answer_message_id=current.answer_message_id
                AND h.input_message_id=current.input_message_id
             JOIN rules r ON r.id=h.rule_id AND r.status='active'
                AND r.content=h.rule_body AND r.updated_at IS h.rule_revision
             JOIN chat_rule_page_evidence e ON e.hit_id=h.id
             WHERE current.id=?1 AND e.finding_json IS NOT NULL
             ORDER BY (e.hit_id=current.id) DESC,e.start_char DESC,e.hit_id LIMIT 4",
        )?;
        let rows = query.query_map([hit_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;
        rows.map(|row| {
            let (hit,rule,revision,start,json)=row?;
            let finding:serde_json::Value=serde_json::from_str(&json)?;
            Ok(serde_json::json!({"hit":hit,"rule_id":rule,"revision":revision,"page_start":start,"finding":finding}))
        }).collect()
    }

    pub(crate) fn record_chat_rule_page(
        &self,
        hit: &PendingChatHit,
        end: usize,
        answer_end: usize,
        applicable: bool,
        confidence: Option<f64>,
        finding: Option<&serde_json::Value>,
        supplied_prior: &[serde_json::Value],
    ) -> Result<bool> {
        let total = hit.rule_content.chars().count();
        anyhow::ensure!(
            end <= total && (end > hit.read_chars || total == 0),
            "invalid rule coverage"
        );
        let tx = self.begin_write_transaction()?;
        if !supplied_prior.is_empty()
            && !self
                .prior_rule_findings(&hit.id)?
                .starts_with(supplied_prior)
        {
            return Ok(false);
        }
        let changed=self.connection.execute(
            "UPDATE chat_rule_hits SET read_chars=?3,
                applicable_seen=applicable_seen OR ?4,
                confidence=CASE WHEN ?4 AND (applicable_seen=0 OR confidence IS NULL OR ?5>confidence) THEN ?5 WHEN applicable_seen=0 AND NOT ?4 THEN ?5 ELSE confidence END,
                status=CASE WHEN ?3<?6 THEN 'pending' WHEN applicable_seen OR ?4 THEN 'applicable' ELSE 'excluded' END,
                updated_at=?7,lease=NULL,lease_until=NULL,error=NULL,retry_after=NULL,page_failures=0
             WHERE id=?1 AND lease=?8 AND julianday(lease_until)>julianday('now') AND read_chars=?2 AND status='pending' AND EXISTS(
                SELECT 1 FROM rules r WHERE r.id=chat_rule_hits.rule_id AND r.status='active'
                AND r.content=chat_rule_hits.rule_body AND r.updated_at IS chat_rule_hits.rule_revision)",
            params![hit.id,i64::try_from(hit.read_chars)?,i64::try_from(end)?,applicable,confidence,i64::try_from(total)?,chrono::Utc::now().to_rfc3339(),hit.lease])? == 1;
        if changed {
            self.connection.execute("INSERT INTO chat_rule_page_evidence(hit_id,start_char,end_char,answer_end_char,applicable,confidence,finding_json) VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![hit.id,i64::try_from(hit.read_chars)?,i64::try_from(end)?,i64::try_from(answer_end)?,applicable,confidence,finding.map(ToString::to_string)])?;
        }
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(changed)
    }

    /// 回填影子判定结果（幂等，只动 pending）。
    pub(crate) fn resolve_chat_hit(
        &self,
        hit_id: &str,
        applicable: bool,
        confidence: Option<f64>,
    ) -> Result<bool> {
        let tx = self.begin_write_transaction()?;
        let changed = resolve_chat_hit_on(&self.connection, hit_id, applicable, confidence)?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(changed)
    }

    /// 最近的对话影子命中（规则管理页审查面读用）。
    pub fn recent_chat_rule_hits(&self, limit: i64) -> Result<Vec<ChatRuleHitView>> {
        let mut statement = self.connection.prepare(
            "SELECT h.id, h.rule_id, COALESCE(h.rule_body,''), h.conversation_id, h.input_message_id,
                    CASE WHEN h.rule_body IS NULL OR r.status<>'active' OR r.content<>h.rule_body OR r.updated_at IS NOT h.rule_revision THEN 'stale' ELSE h.status END, h.confidence, h.created_at
             FROM chat_rule_hits h
             JOIN rules r ON r.id = h.rule_id
             ORDER BY h.created_at DESC
             LIMIT ?1",
        )?;
        let rows = statement.query_map([limit], |row| {
            Ok(ChatRuleHitView {
                id: row.get(0)?,
                rule_id: row.get(1)?,
                rule_content: row.get(2)?,
                conversation_id: row.get(3)?,
                input_message_id: row.get(4)?,
                status: row.get(5)?,
                confidence: row.get(6)?,
                created_at: row.get(7)?,
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }
}
