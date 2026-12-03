use super::{Store, knowledge::content_hash};
use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct EvidenceDependency {
    pub page_id: String,
    pub content_hash: String,
    pub knowledge_epoch: i64,
}

pub(crate) struct CompletedExchange {
    pub id: String,
    pub content: String,
    pub basis: String,
    pub created_at: String,
}

impl Store {
    pub(crate) fn replay_write_result(
        &self,
        conversation: &str,
        call: &crate::ai::tool::ToolCall,
        include_failed: bool,
    ) -> Result<Option<crate::ai::tool::ToolResultMsg>> {
        let Some(run) = &self.chat_run_identity else {
            return Ok(None);
        };
        let records = self.connection.prepare(
            "SELECT id,call_json,status FROM chat_tool_exchanges WHERE conversation_id=?1 AND run_id=?2 AND (status IN ('started','succeeded') OR (?4 AND status='failed')) AND json_extract(call_json,'$.name')=?3 ORDER BY sequence DESC",
        )?.query_map(params![conversation,run.id,call.name,include_failed], |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (id, saved_call, status) in records {
            let saved_call: serde_json::Value = serde_json::from_str(&saved_call)?;
            if saved_call["arguments"] != call.arguments {
                continue;
            }
            if status == "started" {
                return Ok(Some(crate::ai::tool::ToolResultMsg::err(
                    call,
                    "相同写入的结果仍不明确，已阻止重复执行；不能声称成功，请先查询实际状态。",
                )));
            }
            let exchange = self.completed_tool_exchange(conversation, &id)?;
            let saved: serde_json::Value = serde_json::from_str(&exchange.content)?;
            let content = saved["result"]["content"]
                .as_str()
                .context("已执行写入的收据缺失")?;
            let mut result = crate::ai::tool::ToolResultMsg::ok(call, content.to_string());
            if status == "failed" {
                result.success = false;
                result.error_kind = Some(crate::ai::tool::ToolErrorKind::classify(content));
            }
            result.exchange_id = Some(id);
            return Ok(Some(result));
        }
        Ok(None)
    }

    pub(crate) fn tool_exchange_visible(&self, conversation: &str, id: &str) -> Result<bool> {
        let owner: Option<(Option<String>, Option<String>)> = self.connection.query_row(
            "SELECT x.run_id,r.final_message_id FROM chat_tool_exchanges x LEFT JOIN chat_runs r ON r.id=x.run_id WHERE x.conversation_id=?1 AND x.id=?2",
            params![conversation,id], |row| Ok((row.get(0)?,row.get(1)?)),
        ).optional()?;
        let Some((run, message)) = owner else {
            return Ok(false);
        };
        if run.as_deref() == self.chat_run_identity.as_ref().map(|run| run.id.as_str()) {
            return Ok(true);
        }
        Ok(message.is_some_and(|id| {
            self.list_messages(conversation)
                .is_ok_and(|messages| messages.iter().any(|message| message.id == id))
        }))
    }

    pub(crate) fn completed_tool_exchange(
        &self,
        conversation: &str,
        id: &str,
    ) -> Result<CompletedExchange> {
        let exchange = self.saved_tool_exchange(conversation, id)?;
        self.validate_context_evidence(&self.context_evidence("exchange", id)?)?;
        self.validate_exchange_memory(&exchange)?;
        Ok(exchange)
    }

    pub(crate) fn validate_exchange_memory(&self, exchange: &CompletedExchange) -> Result<()> {
        let record: serde_json::Value = serde_json::from_str(&exchange.content)?;
        if record["call"]["name"] == "search_memories" && record["result"]["success"] == true {
            if let Some(value) = record["result"]["content"].as_str().and_then(|s| {
                s.find('{')
                    .and_then(|i| serde_json::from_str::<serde_json::Value>(&s[i..]).ok())
            }) {
                ensure!(
                    value["narrative_memory"] != true || self.narrative_context_current(&value)?,
                    "stale narrative memory exchange"
                );
            }
        }
        Ok(())
    }

    pub(crate) fn saved_tool_exchange(
        &self,
        conversation: &str,
        id: &str,
    ) -> Result<CompletedExchange> {
        let (call, result, hash, created): (String, String, String, String) = self.connection.query_row(
            "SELECT call_json,result_json,result_hash,created_at FROM chat_tool_exchanges WHERE conversation_id=?1 AND id=?2 AND status IN ('succeeded','failed')",
            params![conversation,id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
        )?;
        ensure!(content_hash(&result) == hash, "工具结果版本不匹配");
        let content = serde_json::json!({"call":serde_json::from_str::<serde_json::Value>(&call)?,"result":serde_json::from_str::<serde_json::Value>(&result)?}).to_string();
        Ok(CompletedExchange {
            id: id.into(),
            basis: content_hash(&content),
            content,
            created_at: created,
        })
    }

    pub(crate) fn tool_exchange_for_result(
        &self,
        conversation: &str,
        result: &crate::ai::tool::ToolResultMsg,
    ) -> Result<Option<String>> {
        if let Some(id) = &result.exchange_id {
            return Ok(Some(id.clone()));
        }
        let payload = serde_json::json!({"call_id":result.id,"tool":result.call_name,"success":result.success,"content":result.content}).to_string();
        Ok(self.connection.query_row(
            "SELECT id FROM chat_tool_exchanges WHERE conversation_id=?1 AND call_id=?2 AND result_hash=?3 AND run_id IS ?4 ORDER BY sequence DESC LIMIT 1",
            params![conversation,result.id,content_hash(&payload),self.chat_run_identity.as_ref().map(|run| &run.id)], |row| row.get(0),
        ).optional()?)
    }

    pub(crate) fn tool_checkpoint(&self, run: &str) -> Result<Option<(String, i64)>> {
        Ok(self
            .connection
            .query_row(
                "SELECT summary_node_id,revision FROM chat_tool_checkpoints WHERE run_id=?1",
                [run],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    pub(crate) fn install_tool_checkpoint(
        &self,
        conversation: &str,
        run: &str,
        summary: &str,
        expected: Option<&(String, i64)>,
    ) -> Result<()> {
        let transaction = self.begin_write_transaction()?;
        crate::ai::generation::check(self)?;
        ensure!(
            self.tool_checkpoint(run)?.as_ref() == expected,
            "工具检查点已变化"
        );
        let node = self
            .summary_node_by_id(conversation, summary)?
            .context("工具摘要不存在")?;
        for span in &node.spans {
            ensure!(
                span.source == super::chat_summaries::HistorySource::ToolExchange,
                "工具检查点包含非工具来源"
            );
            let owned: bool = self.connection.query_row("SELECT EXISTS(SELECT 1 FROM chat_tool_exchanges WHERE id=?1 AND run_id=?2 AND conversation_id=?3 AND status IN ('succeeded','failed'))", params![span.message_id,run,conversation], |row| row.get(0))?;
            ensure!(owned, "工具交换不属于当前运行");
        }
        self.connection.execute("INSERT INTO chat_tool_checkpoints(run_id,summary_node_id,revision,updated_at) VALUES(?1,?2,?3,?4) ON CONFLICT(run_id) DO UPDATE SET summary_node_id=excluded.summary_node_id,revision=excluded.revision,updated_at=excluded.updated_at", params![run,summary,expected.map_or(0, |(_, revision)| revision + 1),chrono::Utc::now().to_rfc3339()])?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(())
    }

    pub(crate) fn begin_tool_exchange(
        &self,
        conversation: &str,
        call: &crate::ai::tool::ToolCall,
    ) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let run = self.chat_run_identity.as_ref().map(|run| run.id.as_str());
        let request: Option<String> = if let Some(run) = run {
            self.connection.query_row("SELECT id FROM chat_run_requests WHERE run_id=?1 ORDER BY started_at DESC,id DESC LIMIT 1", [run], |row| row.get(0)).optional()?
        } else {
            None
        };
        self.connection.execute(
            "INSERT INTO chat_tool_exchanges(id,conversation_id,run_id,request_id,call_id,call_json,status,created_at) VALUES(?1,?2,?3,?4,?5,?6,'started',?7)",
            params![id,conversation,run,request,call.id,serde_json::json!({"id":call.id,"name":call.name,"arguments":call.arguments,"raw_arguments":call.raw_arguments}).to_string(),chrono::Utc::now().to_rfc3339()],
        )?;
        Ok(id)
    }

    pub(crate) fn finish_tool_exchange(
        &self,
        id: &str,
        result: &crate::ai::tool::ToolResultMsg,
    ) -> Result<()> {
        let transaction = self.begin_write_transaction()?;
        let payload = serde_json::json!({"call_id":result.id,"tool":result.call_name,"success":result.success,"content":result.content}).to_string();
        let changed = self.connection.execute(
            "UPDATE chat_tool_exchanges SET status=?2,result_json=?3,result_hash=?4,finished_at=?5 WHERE id=?1 AND call_id=?6 AND status='started'",
            params![id,if result.success { "succeeded" } else { "failed" },payload,content_hash(&payload),chrono::Utc::now().to_rfc3339(),result.id],
        )?;
        ensure!(changed == 1, "工具交换已完成或身份不匹配");
        let context = crate::ai::memory::ContextMessage::tool_result(
            result.id.clone(),
            result.content.clone(),
        );
        let dependencies =
            self.capture_context_evidence(&crate::knowledge::candidates_in_context(&[context]))?;
        self.bind_context_evidence("exchange", id, &dependencies)?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(())
    }

    pub(crate) fn capture_context_evidence(
        &self,
        citations: &[crate::knowledge::KnowledgeCitation],
    ) -> Result<Vec<EvidenceDependency>> {
        let mut dependencies = Vec::new();
        for citation in citations {
            let page = self
                .get_wiki_page(&citation.page_slug)?
                .context("上下文来源已不存在")?;
            ensure!(
                !citation.content_hash.is_empty()
                    && citation.content_hash == content_hash(&page.content_md),
                "上下文来源版本已变化"
            );
            let epoch = self.connection.query_row(
                "SELECT knowledge_epoch FROM wiki_pages WHERE id=?1",
                [&page.id],
                |row| row.get(0),
            )?;
            let dependency = EvidenceDependency {
                page_id: page.id,
                content_hash: citation.content_hash.clone(),
                knowledge_epoch: epoch,
            };
            if !dependencies.contains(&dependency) {
                dependencies.push(dependency);
            }
        }
        self.validate_context_evidence(&dependencies)?;
        Ok(dependencies)
    }

    pub(crate) fn validate_context_evidence(
        &self,
        dependencies: &[EvidenceDependency],
    ) -> Result<()> {
        for dependency in dependencies {
            let slug: Option<String> = self
                .connection
                .query_row(
                    "SELECT slug FROM wiki_pages WHERE id=?1 AND knowledge_epoch=?2",
                    params![dependency.page_id, dependency.knowledge_epoch],
                    |row| row.get(0),
                )
                .optional()?;
            let page = self
                .get_wiki_page(&slug.context("上下文来源资格已变化")?)?
                .context("上下文来源已删除")?;
            ensure!(
                content_hash(&page.content_md) == dependency.content_hash,
                "上下文来源正文已变化"
            );
            ensure!(
                !crate::knowledge::dependencies::stale(self, &page.id)?,
                "上下文间接来源已失效"
            );
            ensure!(
                crate::knowledge::select::citation_for_page_explicit(
                    self,
                    &page,
                    "context checkpoint".into(),
                    0
                )?
                .is_some(),
                "上下文来源已撤回"
            );
        }
        Ok(())
    }

    pub(crate) fn context_evidence(&self, kind: &str, id: &str) -> Result<Vec<EvidenceDependency>> {
        self.connection.prepare("SELECT page_id,content_hash,knowledge_epoch FROM chat_evidence_dependencies WHERE artifact_kind=?1 AND artifact_id=?2 ORDER BY page_id")?
            .query_map(params![kind,id], |row| Ok(EvidenceDependency { page_id: row.get(0)?, content_hash: row.get(1)?, knowledge_epoch: row.get(2)? }))?
            .collect::<rusqlite::Result<Vec<_>>>().map_err(Into::into)
    }

    pub(crate) fn bind_context_evidence(
        &self,
        kind: &str,
        id: &str,
        dependencies: &[EvidenceDependency],
    ) -> Result<()> {
        ensure!(!self.connection.is_autocommit(), "证据绑定必须在事务内");
        self.validate_context_evidence(dependencies)?;
        for dependency in dependencies {
            self.connection.execute("INSERT OR IGNORE INTO chat_evidence_dependencies(artifact_kind,artifact_id,page_id,content_hash,knowledge_epoch) VALUES(?1,?2,?3,?4,?5)", params![kind,id,dependency.page_id,dependency.content_hash,dependency.knowledge_epoch])?;
        }
        let saved = self.context_evidence(kind, id)?;
        ensure!(
            dependencies
                .iter()
                .all(|dependency| saved.contains(dependency)),
            "同一产物的证据版本冲突"
        );
        Ok(())
    }
}
