use super::*;
use crate::ai::{budget::BudgetReport, provider::ProviderEvent, tool::ToolSpec};

pub(super) struct Attempt<'a> {
    store: &'a Store,
    key: String,
    owner: String,
    finished: bool,
}

impl<'a> Attempt<'a> {
    pub(super) fn acquire(
        store: &'a Store,
        conversation: &str,
        node: &str,
        provider_basis: &str,
    ) -> Result<Self> {
        let key = content_hash(&json!(["summary_node", conversation, node]).to_string());
        let owner = uuid::Uuid::new_v4().to_string();
        let now = chrono::Utc::now();
        let transaction = store.begin_write_transaction()?;
        let used: i64 = store.connection.query_row(
            "SELECT COALESCE(SUM(physical_requests),0) FROM chat_compaction_attempts WHERE conversation_id=?1 AND updated_at>?2",
            rusqlite::params![conversation, (now - chrono::Duration::minutes(10)).to_rfc3339()],
            |row| row.get(0),
        )?;
        ensure!(
            used < MAX_REQUESTS as i64,
            "会话摘要调用额度已达上限，保留已完成节点"
        );
        let changed = store.connection.execute(
            "INSERT INTO chat_compaction_attempts(basis,conversation_id,status,retry_after,owner,provider_basis,physical_requests,updated_at) VALUES(?1,?2,'running',?3,?4,?6,1,?5) ON CONFLICT(basis) DO UPDATE SET status='running',retry_after=excluded.retry_after,owner=excluded.owner,provider_basis=excluded.provider_basis,physical_requests=chat_compaction_attempts.physical_requests+1,updated_at=excluded.updated_at WHERE chat_compaction_attempts.retry_after<=?5 OR (chat_compaction_attempts.status='failed' AND chat_compaction_attempts.provider_basis IS NOT ?6)",
            rusqlite::params![key,conversation,(now + chrono::Duration::minutes(15)).to_rfc3339(),owner,now.to_rfc3339(),provider_basis],
        )?;
        if changed == 0 {
            let (status, until): (String, String) = store.connection.query_row(
                "SELECT status,retry_after FROM chat_compaction_attempts WHERE basis=?1",
                [&key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            let reason = match status.as_str() {
                "running" => "相同摘要正在生成",
                "failed" => "相同摘要处于失败冷却期",
                "completed" => "相同摘要已有完成记录",
                _ => "相同摘要暂时不可领取",
            };
            anyhow::bail!("{reason}（node={node}, status={status}, retry_after={until}）");
        }
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(Self {
            store,
            key,
            owner,
            finished: false,
        })
    }

    pub(super) fn current(&self) -> Result<()> {
        let current: bool = self.store.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM chat_compaction_attempts WHERE basis=?1 AND owner=?2 AND status='running' AND retry_after>?3)",
            rusqlite::params![self.key,self.owner,chrono::Utc::now().to_rfc3339()], |row| row.get(0),
        )?;
        ensure!(current, "摘要生成占用已失效，拒绝迟到结果");
        Ok(())
    }

    fn observe(&self, report: &BudgetReport, retry: bool) -> Result<()> {
        let transaction = self.store.begin_write_transaction()?;
        self.current()?;
        let used: i64 = self.store.connection.query_row(
            "SELECT COALESCE(SUM(physical_requests),0) FROM chat_compaction_attempts WHERE conversation_id=(SELECT conversation_id FROM chat_compaction_attempts WHERE basis=?1) AND updated_at>?2",
            rusqlite::params![self.key,(chrono::Utc::now()-chrono::Duration::minutes(10)).to_rfc3339()], |row| row.get(0),
        )?;
        ensure!(
            !retry || used < MAX_REQUESTS as i64,
            "会话摘要调用额度已达上限"
        );
        self.store.connection.execute(
            "UPDATE chat_compaction_attempts SET physical_requests=physical_requests+?2,reserved_tokens=reserved_tokens+?3 WHERE basis=?1 AND owner=?4",
            rusqlite::params![self.key,i64::from(retry),i64::try_from(report.input_tokens_after.saturating_add(report.output_reserve))?,self.owner],
        )?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(())
    }

    pub(super) fn record_response(&self, reply: &AiReply) -> Result<()> {
        self.current()?;
        self.store.connection.execute(
            "UPDATE chat_compaction_attempts SET prompt_tokens=CASE WHEN ?3 IS NULL THEN prompt_tokens ELSE COALESCE(prompt_tokens,0)+?3 END,completion_tokens=CASE WHEN ?4 IS NULL THEN completion_tokens ELSE COALESCE(completion_tokens,0)+?4 END,cached_tokens=CASE WHEN ?5 IS NULL THEN cached_tokens ELSE COALESCE(cached_tokens,0)+?5 END WHERE basis=?1 AND owner=?2",
            rusqlite::params![self.key,self.owner,reply.usage.as_ref().map(|usage| i64::try_from(usage.prompt_tokens)).transpose()?,reply.usage.as_ref().map(|usage| i64::try_from(usage.completion_tokens)).transpose()?,reply.usage.as_ref().and_then(|usage| usage.prompt_cached_tokens).map(i64::try_from).transpose()?],
        )?;
        Ok(())
    }

    pub(super) fn finish(&mut self) -> Result<()> {
        self.current()?;
        self.store.connection.execute(
            "UPDATE chat_compaction_attempts SET status='completed' WHERE basis=?1 AND owner=?2",
            rusqlite::params![self.key, self.owner],
        )?;
        self.finished = true;
        Ok(())
    }

    pub(super) fn provider<'b>(&'b self, provider: &'b dyn AiProvider) -> AttemptProvider<'b, 'a> {
        AttemptProvider {
            attempt: self,
            provider,
        }
    }
}

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.store.connection.execute(
                "UPDATE chat_compaction_attempts SET status='failed' WHERE basis=?1 AND owner=?2 AND status='running'",
                rusqlite::params![self.key,self.owner],
            );
        }
    }
}

pub(super) struct AttemptProvider<'a, 'b> {
    attempt: &'a Attempt<'b>,
    provider: &'a dyn AiProvider,
}

impl AiProvider for AttemptProvider<'_, '_> {
    fn tracks_attempts(&self) -> bool {
        self.provider.tracks_attempts()
    }
    fn generate_reply_with_tools(
        &self,
        messages: Vec<ContextMessage>,
        tools: Option<&[ToolSpec]>,
    ) -> Result<AiReply> {
        self.generate_observed(messages, tools, &mut |_| Ok(()))
    }

    fn generate_observed(
        &self,
        messages: Vec<ContextMessage>,
        tools: Option<&[ToolSpec]>,
        observer: &mut dyn FnMut(ProviderEvent<'_>) -> Result<()>,
    ) -> Result<AiReply> {
        let mut previous = None;
        let reply = self
            .provider
            .generate_observed(messages, tools, &mut |event| {
                self.attempt.current()?;
                if let ProviderEvent::Budget {
                    attempt, report, ..
                } = &event
                {
                    if previous != Some(*attempt) {
                        self.attempt.observe(report, previous.is_some())?;
                        previous = Some(*attempt);
                    }
                }
                observer(event)
            })?;
        self.attempt.record_response(&reply)?;
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_and_restarted_workers_share_claims_cooldown_and_late_result_guard() {
        let path = std::env::temp_dir().join(format!("summary-claim-{}.db", uuid::Uuid::new_v4()));
        let store = Store::open(&path).unwrap();
        let conversation = store.create_conversation(Some("claim"), None).unwrap();
        let original = Attempt::acquire(&store, &conversation, "node", "provider-a").unwrap();
        let reopened = Store::open(&path).unwrap();
        assert!(Attempt::acquire(&reopened, &conversation, "node", "provider-b").is_err());
        store
            .connection
            .execute(
                "UPDATE chat_compaction_attempts SET retry_after='2000-01-01'",
                [],
            )
            .unwrap();
        let replacement = Attempt::acquire(&reopened, &conversation, "node", "provider-b").unwrap();
        assert!(original.current().is_err());
        drop(original);
        replacement.current().unwrap();
        drop(replacement);
        assert!(Attempt::acquire(&store, &conversation, "node", "provider-b").is_err());
        let changed_provider =
            Attempt::acquire(&store, &conversation, "node", "provider-c").unwrap();
        drop(changed_provider);
        store
            .connection
            .execute(
                "UPDATE chat_compaction_attempts SET physical_requests=64",
                [],
            )
            .unwrap();
        assert!(Attempt::acquire(&store, &conversation, "other-node", "provider-d").is_err());
        drop(reopened);
        drop(store);
        let _ = std::fs::remove_file(path);
    }
}
