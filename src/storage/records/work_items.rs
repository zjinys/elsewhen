//! Dedicated task discussions and immutable, idempotent user-reported outcomes.
use super::*;
use crate::storage::{NewEvent, WikiPage};
use anyhow::{Context, ensure};

impl Store {
    pub fn open_todo_discussion(&self, id: &str) -> Result<WikiPage> {
        let tx = self.begin_write_transaction()?;
        let todo = self.get_todo(id)?.context("todo_missing")?;
        if let Some(page_id) = &todo.discussion_page_id {
            let slug: Option<String> = self
                .connection
                .query_row("SELECT slug FROM wiki_pages WHERE id=?1", [page_id], |r| {
                    r.get(0)
                })
                .optional()?;
            let page = self
                .get_wiki_page(&slug.context("task_discussion_unavailable")?)?
                .context("task_discussion_unavailable")?;
            ensure!(
                page.kind == "work_item",
                "task_discussion_identity_conflict"
            );
            if let Some(tx) = tx {
                tx.commit()?;
            }
            return Ok(page);
        }
        // Adopt only an unambiguous legacy task page; preserve its ID and chats.
        if let Some(old) = todo
            .related_wiki_slug
            .as_deref()
            .map(|slug| self.get_wiki_page(slug))
            .transpose()?
            .flatten()
        {
            let markers = old
                .tags
                .iter()
                .filter(|tag| tag.starts_with("work-item-id:"))
                .collect::<Vec<_>>();
            if !markers.is_empty() {
                let marker = format!("work-item-id:{}", todo.id);
                let shared: i64 = self.connection.query_row(
                    "SELECT count(*) FROM todos WHERE related_wiki_slug=?1",
                    [&old.slug],
                    |r| r.get(0),
                )?;
                let dependencies: bool = self.connection.query_row("SELECT EXISTS(SELECT 1 FROM knowledge_dependencies WHERE upstream_id=?1 OR page_id=?1) OR EXISTS(SELECT 1 FROM knowledge_source_pages WHERE page_id=?1) OR EXISTS(SELECT 1 FROM wiki_pages WHERE based_on=?2) OR EXISTS(SELECT 1 FROM knowledge_topic_plan_pages WHERE page_id=?1)", params![old.id,old.slug], |r|r.get(0))?;
                ensure!(
                    markers.len() == 1
                        && markers[0] == &marker
                        && shared == 1
                        && !dependencies
                        && old.source_event_ids.is_empty(),
                    "task_legacy_discussion_requires_review"
                );
                self.connection.execute(
                    "UPDATE wiki_pages SET kind='work_item',area='process',content_type=?2 WHERE id=?1",
                    params![old.id,format!("todo:{}",id)],
                )?;
                self.sync_record_wiki_page(&old.id, false)?;
                self.connection.execute("UPDATE todos SET discussion_page_id=?2,related_wiki_slug=NULL,updated_at=?3 WHERE id=?1", params![id,old.id,chrono::Utc::now().to_rfc3339()])?;
                self.sync_record_todo(id, false)?;
                if let Some(tx) = tx {
                    tx.commit()?;
                }
                return self
                    .get_wiki_page(&old.slug)?
                    .context("task_discussion_unavailable");
            }
        }
        // Stable identities also converge when two devices first open offline.
        let page_id = format!("work-item-{}", todo.id);
        let slug = format!("work-item/{}", todo.id);
        if let Some(page) = self.get_wiki_page(&slug)? {
            ensure!(
                page.id == page_id && page.kind == "work_item",
                "task_discussion_identity_conflict"
            );
        } else {
            let now = chrono::Utc::now().to_rfc3339();
            let content = format!("# {}", todo.title);
            self.connection.execute(
                "INSERT INTO wiki_pages(id,slug,kind,title,summary,content_md,tags,source_event_ids,evidence_count,first_seen_at,last_seen_at,status,created_at,updated_at,area,content_type) VALUES(?1,?2,'work_item',?3,'',?4,'[]','[]',0,?5,?5,'active',?5,?5,'process',?6)",
                params![page_id,slug,todo.title,content,now,format!("todo:{}",id)])?;
            self.sync_record_wiki_page(&page_id, false)?;
            self.record_wiki_revision(&page_id, &content, "Task discussion created", None)?;
        }
        self.connection.execute(
            "UPDATE todos SET discussion_page_id=?2,updated_at=?3 WHERE id=?1",
            params![id, page_id, chrono::Utc::now().to_rfc3339()],
        )?;
        self.sync_record_todo(id, false)?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        self.get_wiki_page(&slug)?
            .context("task_discussion_unavailable")
    }

    /// Exact owner lookup includes archived tasks, never guesses from references.
    pub fn todo_for_discussion(&self, page_id: &str) -> Result<Option<Todo>> {
        let id: Option<String> = self
            .connection
            .query_row(
                "SELECT id FROM todos WHERE discussion_page_id=?1",
                [page_id],
                |r| r.get(0),
            )
            .optional()?;
        id.map(|id| self.get_todo(&id))
            .transpose()
            .map(Option::flatten)
    }

    /// Input, event, jobs and replication share one write transaction. AI is absent.
    pub fn record_todo_result(
        &self,
        id: &str,
        text: &str,
        key: &str,
        corrects: Option<&str>,
    ) -> Result<String> {
        let text = text.trim();
        ensure!(
            !text.is_empty() && text.chars().count() <= 65536,
            "task_result_invalid"
        );
        ensure!(
            !key.trim().is_empty() && key.len() <= 200,
            "task_result_key_invalid"
        );
        let tx = self.begin_write_transaction()?;
        let existing: Option<(String,Option<String>,String,String,Option<String>)> = self.connection.query_row(
            "SELECT event_id,json_extract(todo_context,'$.todo_id'),raw_text,source,json_extract(todo_context,'$.corrects_event_id') FROM input_records WHERE idempotency_key=?1", [key],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional()?;
        if let Some((event, owner, raw, source, old_correction)) = existing {
            ensure!(
                owner.as_deref() == Some(id)
                    && raw == text
                    && source == "task_result"
                    && old_correction.as_deref() == corrects,
                "task_result_idempotency_conflict"
            );
            if let Some(tx) = tx {
                tx.commit()?;
            }
            return Ok(event);
        }
        let todo = self.get_todo(id)?.context("todo_missing")?;
        if let Some(previous) = corrects {
            let belongs: bool = self.connection.query_row("SELECT EXISTS(SELECT 1 FROM input_records WHERE event_id=?1 AND source='task_result' AND json_extract(todo_context,'$.todo_id')=?2)", params![previous,id], |r|r.get(0))?;
            ensure!(belongs, "task_result_correction_wrong_task");
            let superseded: bool = self.connection.query_row("SELECT EXISTS(SELECT 1 FROM input_records WHERE source='task_result' AND json_extract(todo_context,'$.corrects_event_id')=?1)", [previous], |r|r.get(0))?;
            ensure!(!superseded, "task_result_already_corrected");
        }
        let context = serde_json::json!({"todo_id":id,"corrects_event_id":corrects,"title":todo.title,"status":todo.status.as_str(),"priority":todo.priority,"due_at":todo.due_at,"updated_at":todo.updated_at,"reported_by":"user","verification":"user_report_only"}).to_string();
        let now = chrono::Utc::now().to_rfc3339();
        let input = self.create_input_record(text, "task_result", Some(key))?;
        self.connection.execute(
            "UPDATE input_records SET todo_context=?2,updated_at=?3 WHERE id=?1",
            params![input.id, context, now],
        )?;
        // The combined capture is the only operation that carries the input relation.
        let event_id = self.insert_event_with_input(
            NewEvent {
                source: "task_result",
                ..NewEvent::now(text)
            },
            Some(&input.id),
        )?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(event_id)
    }

    pub fn todo_results(&self, id: &str) -> Result<serde_json::Value> {
        let mut stmt = self.connection.prepare("SELECT i.event_id,i.raw_text,i.todo_context,i.created_at,COALESCE(j.status,'missing') FROM input_records i LEFT JOIN knowledge_digest_jobs j ON j.event_id=i.event_id WHERE json_extract(i.todo_context,'$.todo_id')=?1 AND i.source='task_result' ORDER BY i.created_at DESC")?;
        let rows = stmt
            .query_map([id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut results = Vec::new();
        let all_pages = self.list_wiki_pages(None, None)?;
        let proposals = self.knowledge_proposals(None)?;
        for (event, text, context, created_at, status) in rows {
            let pages = all_pages
                .iter()
                .filter(|p| p.source_event_ids.contains(&event))
                .collect::<Vec<_>>();
            let corrected: bool = self.connection.query_row("SELECT EXISTS(SELECT 1 FROM input_records WHERE source='task_result' AND json_extract(todo_context,'$.corrects_event_id')=?1)", [&event], |r|r.get(0))?;
            let pending = proposals
                .iter()
                .filter(|p| p.event_ids.contains(&event) && p.status == "pending")
                .map(|p| serde_json::json!({"id":p.id,"slug":p.target_slug,"title":p.title}))
                .collect::<Vec<_>>();
            results.push(serde_json::json!({"event_id":event,"corrected":corrected,"proposals":pending,"text":text,"context":context.and_then(|c|serde_json::from_str::<serde_json::Value>(&c).ok()),"created_at":created_at,"status":status,"pages":pages.iter().map(|p|serde_json::json!({"slug":p.slug,"title":p.title})).collect::<Vec<_>>() }));
        }
        Ok(serde_json::json!({"results":results}))
    }
}
