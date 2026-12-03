//! User-requested long knowledge work, independent from foreground chat locks.
use super::*;
#[cfg(test)]
mod tests;
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Task {
    pub id: String,
    pub conversation_id: String,
    pub conversation_title: String,
    pub trigger_message_id: String,
    pub title: String,
    pub status: String,
    pub phase: String,
    pub progress_json: String,
    pub result_page_slug: Option<String>,
    pub result_message_id: Option<String>,
    pub error_text: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub unread: bool,
}

thread_local! { static ACTIVE:std::cell::RefCell<Option<(PathBuf,String,String,Instant)>>=const {std::cell::RefCell::new(None)}; }
struct Scope;
impl Drop for Scope {
    fn drop(&mut self) {
        ACTIVE.with(|slot| *slot.borrow_mut() = None);
    }
}

pub(crate) fn request_message(store: &Store) -> Result<Option<String>> {
    ACTIVE.with(|slot| {
        let active = slot.borrow();
        let Some((_, id, _, _)) = active
            .as_ref()
            .filter(|(path, _, _, _)| *path == store.path)
        else {
            return Ok(None);
        };
        Ok(Some(store.connection.query_row(
            "SELECT trigger_message_id FROM chat_background_tasks WHERE id=?1",
            [id],
            |r| r.get(0),
        )?))
    })
}

#[derive(Debug)]
pub(crate) struct BackgroundQueryStopped;
impl std::fmt::Display for BackgroundQueryStopped {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("background_query_stopped")
    }
}
impl std::error::Error for BackgroundQueryStopped {}

pub(crate) fn check(store: &Store) -> Result<()> {
    ACTIVE.with(|slot|->Result<()> {
        let active=slot.borrow();let Some((path,id,owner,started))=active.as_ref() else{return Ok(());};
        if *path!=store.path {return Ok(());}
        anyhow::ensure!(started.elapsed()<Duration::from_secs(600),crate::ai::generation::ExecutionLimit("background_query_time_limit"));
        let valid:bool=store.connection.query_row("SELECT EXISTS(SELECT 1 FROM chat_background_tasks WHERE id=?1 AND status='running' AND executor_id=?2 AND lease_until>?3)",params![id,owner,chrono::Utc::now().to_rfc3339()],|row|row.get(0))?;
        anyhow::ensure!(valid,BackgroundQueryStopped);
        store.connection.execute("UPDATE chat_background_tasks SET lease_until=?3 WHERE id=?1 AND executor_id=?2 AND status='running' AND julianday(lease_until)<julianday('now','+4 minutes')",params![id,owner,(chrono::Utc::now()+chrono::Duration::minutes(5)).to_rfc3339()])?;
        Ok(())
    })
}

pub(crate) fn event(store: &Store, kind: &str, value: &serde_json::Value) -> Result<()> {
    ACTIVE.with(|slot|->Result<()> {
        let active=slot.borrow();let Some((path,id,owner,_))=active.as_ref() else{return Ok(());};
        if *path!=store.path {return Ok(());}
        if kind=="phase" {
            store.connection.execute("UPDATE chat_background_tasks SET phase=?3 WHERE id=?1 AND executor_id=?2 AND status='running'",params![id,owner,value["phase"].as_str().unwrap_or("processing")])?;
        } else if kind=="answer_repair" {
            store.connection.execute("UPDATE chat_background_tasks SET progress_json=json_set(progress_json,'$.repair_action',?3,'$.repair_attempt',1) WHERE id=?1 AND executor_id=?2 AND status='running'",
                params![id,owner,value["action"].as_str()])?;
        } else if kind=="knowledge_summary_state" {
            store.connection.execute("UPDATE chat_background_tasks SET progress_json=json_set(progress_json,'$.last_page',?3,'$.last_summary_state',?4) WHERE id=?1 AND executor_id=?2 AND status='running'",
                params![id,owner,value["page_slug"].as_str(),value["state"]["generation"].as_str()])?;
        }
        store.connection.execute("UPDATE chat_background_tasks SET progress_json=json_set(progress_json,'$.requests',COALESCE((SELECT json_extract(payload,'$.requests') FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query' AND json_extract(payload,'$.request_message_id')=trigger_message_id ORDER BY updated_at DESC LIMIT 1),0)) WHERE id=?1 AND executor_id=?2 AND status='running'",params![id,owner])?;
        Ok(())
    })
}

pub(crate) fn list(store: &Store) -> Result<Vec<Task>> {
    Ok(store.connection.prepare("SELECT t.id,t.conversation_id,c.title,t.trigger_message_id,t.title,t.status,t.phase,json_patch(t.progress_json,COALESCE((SELECT json_object('requests',json_extract(k.payload,'$.requests'),'pages_total',json_array_length(k.payload,'$.pages'),'pages_ready',(SELECT COUNT(*) FROM json_each(k.payload,'$.pages') WHERE json_extract(value,'$.summary_state')='ready')) FROM knowledge_synthesis_checkpoints k WHERE k.node_type='knowledge-query' AND json_extract(k.payload,'$.request_message_id')=t.trigger_message_id ORDER BY k.updated_at DESC LIMIT 1),'{}')),t.result_page_slug,t.result_message_id,t.error_text,t.created_at,t.started_at,t.finished_at,t.seen_at IS NULL FROM chat_background_tasks t JOIN conversations c ON c.id=t.conversation_id WHERE t.status IN ('queued','running','cancelling','pending_delivery') OR t.seen_at IS NULL OR julianday(COALESCE(t.finished_at,t.created_at))>=julianday('now','-7 days') ORDER BY CASE t.status WHEN 'running' THEN 0 WHEN 'cancelling' THEN 0 WHEN 'queued' THEN 1 WHEN 'pending_delivery' THEN 2 ELSE 3 END,CASE WHEN t.status IN ('queued','running','cancelling','pending_delivery') THEN 0 WHEN t.seen_at IS NULL THEN 0 ELSE 1 END,CASE WHEN t.status IN ('queued','running','cancelling','pending_delivery') THEN t.created_at ELSE '' END ASC,COALESCE(t.finished_at,t.created_at) DESC,t.id LIMIT 30")?
        .query_map([],|r|Ok(Task{id:r.get(0)?,conversation_id:r.get(1)?,conversation_title:r.get::<_,Option<String>>(2)?.unwrap_or_default(),trigger_message_id:r.get(3)?,title:r.get(4)?,status:r.get(5)?,phase:r.get(6)?,progress_json:r.get(7)?,result_page_slug:r.get(8)?,result_message_id:r.get(9)?,error_text:r.get(10)?,created_at:r.get(11)?,started_at:r.get(12)?,finished_at:r.get(13)?,unread:r.get(14)?}))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(crate) fn acknowledge(store: &Store, id: &str) -> Result<()> {
    store.connection.execute(
        "UPDATE chat_background_tasks SET seen_at=?2 WHERE id=?1 AND status IN ('completed','failed','cancelled','interrupted')",
        params![id, chrono::Utc::now().to_rfc3339()],
    )?;
    Ok(())
}
pub(crate) fn cancel(store: &Store, id: &str) -> Result<()> {
    store.connection.execute("UPDATE chat_background_tasks SET status=CASE WHEN status='queued' THEN 'cancelled' ELSE 'cancelling' END,phase=CASE WHEN status='queued' THEN 'cancelled' ELSE 'cancelling' END,finished_at=CASE WHEN status='queued' THEN ?2 ELSE finished_at END WHERE id=?1 AND status IN ('queued','running')",params![id,chrono::Utc::now().to_rfc3339()])?;
    Ok(())
}

/// 由用户显式重试失败、中断或已取消的后台任务；保留原触发消息，但重新发现知识页。
/// 已有成果页或已投递回复的任务禁止重跑，避免重复生成或破坏既定交付结果。
pub(crate) fn retry(store: &Store, id: &str) -> Result<()> {
    requeue(store, id)?;
    wake(&store.path)?;
    Ok(())
}

fn requeue(store: &Store, id: &str) -> Result<()> {
    let tx = store.begin_write_transaction()?;
    let state: Option<(String, String, Option<String>, Option<String>, Option<String>, Option<String>)> = store
        .connection
        .query_row(
            "SELECT status, trigger_message_id, result_page_slug, result_message_id, pending_message, error_text FROM chat_background_tasks WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()?;
    let (status, trigger_message_id, result_page_slug, result_message_id, pending_message, _) =
        state.with_context(|| format!("后台任务不存在: {id}"))?;
    anyhow::ensure!(
        matches!(status.as_str(), "failed" | "interrupted" | "cancelled"),
        "当前状态（{status}）不支持重试"
    );
    anyhow::ensure!(
        result_page_slug.is_none() && result_message_id.is_none() && pending_message.is_none(),
        "该任务已产生结果，无需重试"
    );
    let updated = store.connection.execute(
        "UPDATE chat_background_tasks
         SET status='queued', phase='queued', executor_id=NULL, lease_until=NULL,
             error_kind=NULL, error_text=NULL, progress_json='{}', started_at=NULL, finished_at=NULL, seen_at=NULL
         WHERE id=?1
           AND status IN ('failed','interrupted','cancelled')
           AND result_page_slug IS NULL AND result_message_id IS NULL AND pending_message IS NULL",
        [id],
    )?;
    anyhow::ensure!(updated == 1, "后台任务状态已变化，无法重试");
    // A retry is a fresh discovery pass. The old checkpoint can contain a
    // broad, already-expanded page list from an earlier implementation or
    // failed run; retaining it makes retry bypass the current page bound.
    store.connection.execute(
        "DELETE FROM knowledge_synthesis_checkpoints
         WHERE node_type='knowledge-query'
           AND json_extract(payload,'$.request_message_id')=?1",
        [&trigger_message_id],
    )?;
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(())
}
pub(crate) fn recover(store: &Store) -> Result<usize> {
    Ok(store.connection.execute("UPDATE chat_background_tasks SET status=CASE WHEN status='cancelling' THEN 'cancelled' ELSE 'interrupted' END,error_kind='lease_expired',error_text='后台任务中断，已完成摘要保留；未自动重放',finished_at=?1 WHERE status IN ('running','cancelling') AND lease_until<=?1",[chrono::Utc::now().to_rfc3339()])?)
}

/// Queue registration and the foreground acceptance are all-or-nothing. The
/// foreground run is terminal before any slow provider operation starts.
pub(crate) fn handoff(
    store: &Store,
    run: &crate::storage::chat_runs::ChatRun,
    owner: &str,
) -> Result<bool> {
    let question = store
        .message_content(&run.input_message_id)?
        .context("background query input missing")?;
    if !super::query_delivery::should_background(store, &question)? {
        return Ok(false);
    }
    let tx = store.begin_write_transaction()?;
    store.check_chat_run_owner(&run.id, owner)?;
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    store.connection.execute("INSERT OR IGNORE INTO chat_background_tasks(id,conversation_id,trigger_message_id,acceptance_run_id,question,title,status,created_at) VALUES(?1,?2,?3,?4,?5,?6,'queued',?7)",
        params![id,run.conversation_id,run.input_message_id,run.id,question,question.chars().take(100).collect::<String>(),now])?;
    let receipt = if crate::language::runtime_ui_locale().starts_with("en") {
        "I’ve queued this as a background knowledge task. You can keep chatting. When it finishes, I’ll save a sourced knowledge page and post a summary here."
    } else {
        "已将这次整理加入后台任务队列，你可以继续新的对话。完成后会生成带来源的知识页，并在这里发一条汇总。"
    };
    store.finish_chat_run(&run.id, owner, "completed", Some(receipt), None)?;
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(true)
}

fn claim(store: &Store, owner: &str) -> Result<Option<(String, String, String)>> {
    recover(store)?;
    let tx = store.begin_write_transaction()?;
    let active:bool=store.connection.query_row("SELECT EXISTS(SELECT 1 FROM chat_background_tasks WHERE status IN ('running','cancelling'))",[],|row|row.get(0))?;
    if active {
        return Ok(None);
    }
    let next:Option<(String,String,String)>=store.connection.query_row("SELECT id,conversation_id,question FROM chat_background_tasks WHERE status='queued' ORDER BY created_at,rowid LIMIT 1",[],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).optional()?;
    if let Some((id, _, _)) = &next {
        let now = chrono::Utc::now();
        store.connection.execute("UPDATE chat_background_tasks SET status='running',phase='discovering',executor_id=?2,lease_until=?3,started_at=?4 WHERE id=?1 AND status='queued'",params![id,owner,(now+chrono::Duration::minutes(5)).to_rfc3339(),now.to_rfc3339()])?;
    }
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(next)
}

pub(crate) fn resume_delivery(store: &Store) -> Result<usize> {
    store.recover_expired_chat_runs()?;
    deliver_pending(store)
}

pub(crate) fn maintain(store: &Store) -> Result<()> {
    recover(store)?;
    let delivery = resume_delivery(store);
    let queued: bool = store.connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM chat_background_tasks WHERE status='queued')",
        [],
        |row| row.get(0),
    )?;
    if queued && !store.provider_keys_sealed()? {
        wake(&store.path)?;
    }
    delivery?;
    Ok(())
}

/// Stage a completed result while the foreground has a frozen provider request.
/// The page is already readable; only the conversation notification waits.
pub(crate) fn deliver_pending(store: &Store) -> Result<usize> {
    let tx = store.begin_write_transaction()?;
    let rows=store.connection.prepare("SELECT id,conversation_id,trigger_message_id,pending_message FROM chat_background_tasks t WHERE status='pending_delivery' AND NOT EXISTS(SELECT 1 FROM chat_runs r WHERE r.conversation_id=t.conversation_id AND r.status IN ('preparing','running','cancelling')) ORDER BY created_at,id")?
        .query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, conversation, input, message) in &rows {
        let message_id = store.insert_message_with_kind(
            conversation,
            "assistant",
            message,
            None,
            Some(input),
            "background_result",
            Some(id),
        )?;
        store.connection.execute("UPDATE chat_background_tasks SET status='completed',phase='completed',result_message_id=?2,pending_message=NULL,finished_at=?3 WHERE id=?1 AND status='pending_delivery'",params![id,message_id,chrono::Utc::now().to_rfc3339()])?;
    }
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(rows.len())
}

// Half the actual serialized request headroom remains available for framing,
// repair history and review. No independent 12K ceiling on source metadata.
fn receipt_budget(headroom: Option<usize>) -> usize {
    headroom.map(|tokens| tokens / 2).unwrap_or(12000)
}

fn run_query(
    store: &Store,
    provider: &dyn AiProvider,
    conversation: &str,
    question: &str,
) -> Result<String> {
    let mode = crate::ai::conversation::requested_knowledge_reading_mode(question);
    let mut task = query_summary::Allowance::for_query(store, conversation, question, mode, &[])?;
    let _scope = task.enter(store);
    let _exit = task.track_exit(store);
    let request_message = request_message(store)?.context("background_request_missing")?;
    let task_id: String = store.connection.query_row(
        "SELECT id FROM chat_background_tasks WHERE trigger_message_id=?1",
        [&request_message],
        |row| row.get(0),
    )?;
    let bundle = store.capture_prompt_bundle(
        "background_task",
        &format!("query:{task_id}:{}", uuid::Uuid::new_v4()),
    )?;
    let _prompts = store.use_prompt_bundle(&bundle);
    let contract = super::delivery_contract::Contract::create(
        store,
        &task_id,
        &request_message,
        conversation,
        question,
        mode,
        &bundle,
    )?;
    task.bind_contract(store, &contract)?;
    let headroom = provider.input_headroom(&[], None)?;
    let model = headroom
        .as_ref()
        .map(|(_, model)| model.as_str())
        .unwrap_or("");
    let channel = synthesis::Channel {
        provider,
        provider_name: "background-knowledge-query",
        result_budget: Some((
            receipt_budget(headroom.as_ref().map(|(tokens, _)| *tokens)),
            model,
        )),
    };
    let request = synthesis::Request {
        question: question.into(),
        sub_questions: vec![question.chars().take(300).collect()],
        page_slugs: vec![],
        queries: vec![],
    };
    event(store, "phase", &serde_json::json!({"phase":"summarizing"}))?;
    let receipt = synthesis::summarize_query(store, conversation, &channel, &request, mode)?;
    let evidence: serde_json::Value = serde_json::from_str(&receipt)?;
    if evidence["coverage"]["pages_summarized"]
        .as_u64()
        .unwrap_or(0)
        == 0
    {
        task.answer_failure(store, "background_no_usable_sources")?;
        bail!("background_no_usable_sources");
    }
    let mut receipts = vec![receipt];
    let mut requirements = serde_json::Value::Null;
    let mut previous_draft = String::new();
    for attempt in 0..2 {
        check(store)?;
        event(
            store,
            "phase",
            &serde_json::json!({"phase":"writing_background_result"}),
        )?;
        let input = serde_json::json!({"question":question,"delivery_contract":contract,"actual_read_receipts":receipts,"previous_draft":previous_draft,"repair_requirements":requirements});
        let mut messages = vec![
            ContextMessage::new(
                "system",
                store.render_processing_instruction(
                    "background_writer",
                    &[("language", contract.language_directive.clone())],
                )?,
            ),
            ContextMessage::new("user", input.to_string()),
        ];
        messages[0].content.push_str(&format!(
            "\n{}",
            store.render_processing_instruction("background_draft_format", &[])?
        ));
        if contract.deliverable == "guide" {
            messages[0]
                .content
                .push_str(&format!("\n{}", answer_check::GUIDE_REQUIREMENTS));
        }
        let reply = crate::ai::generation::tool_request(
            store,
            provider,
            "background-knowledge-query",
            messages,
            "writing_background_result",
        )?;
        if let Some(usage) = &reply.usage {
            store.record_token_usage(
                Some(conversation),
                usage.prompt_tokens as i64,
                usage.completion_tokens as i64,
                usage.total_tokens as i64,
                reply.model.as_deref(),
            )?;
        }
        let raw = structured_text(&reply, "后台知识答复")?;
        let body = match super::answer_draft::render(
            raw,
            &receipts,
            contract.output_language.starts_with("en"),
        ) {
            Ok(body) => body,
            Err(error) if attempt == 0 => {
                event(
                    store,
                    "answer_repair",
                    &serde_json::json!({"action":"revise_answer"}),
                )?;
                requirements = serde_json::json!({"draft_format_error":error.to_string(),"required_fix":"Return only the required JSON schema. Each paragraph needs current source_slugs; combine the action, its conditions and precautions in the same paragraph. Do not place citation syntax in text."});
                previous_draft = raw.into();
                continue;
            }
            Err(_) => bail!("background_draft_invalid_after_repair"),
        };
        let answer = answer_check::append_source_qualifications(
            &body,
            &receipts,
            contract.output_language.starts_with("en"),
        )?;
        event(
            store,
            "phase",
            &serde_json::json!({"phase":"checking_knowledge_answer"}),
        )?;
        let verdict = answer_check::review_guide(
            store,
            provider,
            "background-knowledge-query",
            question,
            &answer,
            &receipts,
        )?;
        task.answer_review(store, &answer, &verdict)?;
        if verdict.decision == answer_check::Decision::Pass {
            let candidates = receipts
                .iter()
                .map(|raw| ContextMessage::tool_result("receipt".into(), raw.clone()))
                .collect::<Vec<_>>();
            let candidates = candidates_in_context(&candidates);
            anyhow::ensure!(
                task.finish_answer(store, &candidates, &answer, true)?,
                "background_sources_changed_after_review"
            );
            query_delivery::authorize(store, conversation, &answer, &answer)?;
            return Ok(answer);
        }
        if attempt == 0 {
            let action = verdict.repair_action(question);
            event(
                store,
                "answer_repair",
                &serde_json::json!({"action":action}),
            )?;
            if let Some(gap) = verdict.verification_request(question) {
                event(
                    store,
                    "phase",
                    &serde_json::json!({"phase":"verifying_evidence"}),
                )?;
                receipts.push(synthesis::summarize_query(
                    store,
                    conversation,
                    &channel,
                    &gap,
                    "verify",
                )?);
            }
            requirements = answer_check::repair_requirements(&verdict, &receipts)?;
            requirements["next_action"] = action.into();
            requirements["gap_policy"] = "Use only authorized receipts; if missing detail cannot be established, disclose the specific gap and narrow the answer. Never invent an operational detail to satisfy a requirement.".into();
            previous_draft = answer;
        } else if verdict.decision == answer_check::Decision::Insufficient {
            task.answer_failure(store, "background_evidence_insufficient")?;
            bail!("background_evidence_insufficient");
        }
    }
    task.answer_failure(store, "background_answer_rejected_after_repair")?;
    bail!("background_answer_rejected_after_repair")
}

fn execute(
    store: &Store,
    id: &str,
    owner: &str,
    conversation: &str,
    question: &str,
    provider: &dyn AiProvider,
) -> Result<()> {
    ACTIVE.with(|slot| {
        *slot.borrow_mut() = Some((store.path.clone(), id.into(), owner.into(), Instant::now()))
    });
    let _scope = Scope;
    let answer = run_query(store, provider, conversation, question)?;
    check(store)?;
    let tx = store.begin_write_transaction()?;
    let summary = query_delivery::publish_in_tx(store, conversation, &answer)?
        .context("background query delivery not authorized")?;
    let page: String = store.connection.query_row("SELECT json_extract(payload,'$.result_page.slug') FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query' AND json_extract(payload,'$.conversation_id')=?1 AND json_extract(payload,'$.delivery_content_hash')=?2 AND json_extract(payload,'$.request_message_id')=?3",params![conversation,content_hash(&answer),request_message(store)?],|row|row.get(0))?;
    check(store)?;
    store.connection.execute("UPDATE chat_background_tasks SET status='pending_delivery',phase='pending_delivery',result_page_slug=?3,pending_message=?4 WHERE id=?1 AND executor_id=?2 AND status='running'",params![id,owner,page,summary])?;
    // Persist the reviewed artifact and notification outbox atomically before
    // attempting delivery. A local message failure must not rerun paid work.
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(())
}

fn record_failure(store: &Store, id: &str, owner: &str, error: &anyhow::Error) -> Result<()> {
    // Only stable categories reach storage/UI. Provider URLs, response bodies,
    // request text and credentials never become diagnostic messages.
    let detail = format!("{error:#}");
    let (kind, text) = if error
        .chain()
        .any(|cause| cause.to_string().starts_with("provider_key_locked（"))
    {
        (
            "provider_key_locked",
            "本机模型凭据未恢复，请检查系统密钥库后再重试",
        )
    } else if detail == "background_no_usable_sources" {
        (
            "no_usable_sources",
            "没有可用于回答的来源摘要，请检查资料或模型渠道后重试",
        )
    } else if detail == "background_evidence_insufficient" {
        (
            "evidence_insufficient",
            "资料不足以完成原要求；已尝试补充依据或说明缺口，未发布不合格知识页",
        )
    } else if detail.contains("delivery_contract")
        || detail.contains("delivery_review")
        || detail.contains("delivery_body")
    {
        (
            "delivery_contract_invalid",
            "任务要求与审核依据不一致，已停止发布",
        )
    } else if detail.contains("sources_changed") || detail.contains("source_changed") {
        (
            "sources_changed",
            "来源在审核后已变化，请重试以使用当前版本",
        )
    } else if detail.contains("time_limit") {
        ("time_limit", "整理超过执行时间上限，已完成摘要保留")
    } else if detail.contains("budget") || detail.contains("task_limit") {
        ("budget_exhausted", "整理预算不足，已完成摘要保留")
    } else if detail.starts_with("background_draft_") {
        (
            "model_output_incomplete",
            "正文结构或来源标记不完整，未发布知识页；已完成摘要保留",
        )
    } else if detail.contains("输出上限") || detail.contains("响应为空") {
        ("model_output_incomplete", "模型输出不完整，已完成摘要保留")
    } else if detail.contains("rejected")
        || detail.contains("review")
        || detail.contains("knowledge_answer_")
    {
        ("answer_review_failed", "答案未通过来源审核，已完成摘要保留")
    } else if detail.contains("request")
        || detail.contains("timeout")
        || detail.contains("provider")
    {
        ("provider_failed", "模型请求失败，已完成摘要保留")
    } else {
        ("query_incomplete", "后台整理未完成，已完成摘要保留")
    };
    store.connection.execute("UPDATE chat_background_tasks SET status=CASE WHEN status='cancelling' THEN 'cancelled' ELSE 'failed' END,error_kind=?3,error_text=?4,finished_at=?5 WHERE id=?1 AND executor_id=?2 AND status IN ('running','cancelling')",params![id,owner,kind,text,chrono::Utc::now().to_rfc3339()])?;
    Ok(())
}

fn local_workers() -> &'static Mutex<HashSet<PathBuf>> {
    static WORKERS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    WORKERS.get_or_init(Default::default)
}

fn run_claimed(
    store: &Store,
    id: &str,
    owner: &str,
    execute: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(execute))
        .unwrap_or_else(|_| Err(anyhow::anyhow!("background_worker_panicked")));
    if let Err(error) = result {
        record_failure(store, id, owner, &error)?;
    }
    Ok(())
}

pub(crate) fn wake(path: &Path) -> Result<()> {
    let mut running = local_workers().lock().unwrap_or_else(|e| e.into_inner());
    if !running.insert(path.to_owned()) {
        return Ok(());
    }
    let path = path.to_owned();
    let release = path.clone();
    let spawn=std::thread::Builder::new().name("chat-background-serial".into()).spawn(move||{
        let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||->Result<()> {
            let store=Store::open(&path)?;
            loop {
                if deliver_pending(&store).is_err() {
                    crate::logging::log_always("background result delivery deferred; local retry pending");
                    std::thread::sleep(Duration::from_secs(1));
                }
                let owner=uuid::Uuid::new_v4().to_string();
                let Some((id,conversation,question))=claim(&store,&owner)? else {
                    // Serialize the final empty check with wake(). An enqueue
                    // racing this check either keeps this worker alive or
                    // observes the removed registration and starts the next.
                    let mut workers=local_workers().lock().unwrap_or_else(|e|e.into_inner());
                    let ready:bool=store.connection.query_row("SELECT EXISTS(SELECT 1 FROM chat_background_tasks t WHERE status IN ('queued','running','cancelling') OR (status='pending_delivery' AND NOT EXISTS(SELECT 1 FROM chat_runs r WHERE r.conversation_id=t.conversation_id AND r.status IN ('preparing','running','cancelling'))))",[],|row|row.get(0))?;
                    if ready {drop(workers);std::thread::sleep(Duration::from_secs(1));continue;}
                    workers.remove(&path);return Ok(());
                };
                run_claimed(&store,&id,&owner,||->Result<()> {
                    let provider=crate::ai::provider::knowledge_query_provider_chain(&store)?.context("no usable provider")?;
                    execute(&store,&id,&owner,&conversation,&question,provider.as_ref())
                })?;
            }
        }));
        if !matches!(result,Ok(Ok(()))) {
            crate::logging::log_always("background knowledge worker interrupted");
            local_workers().lock().unwrap_or_else(|e|e.into_inner()).remove(&path);
        }
    });
    if let Err(error) = spawn {
        running.remove(&release);
        return Err(error.into());
    }
    Ok(())
}
