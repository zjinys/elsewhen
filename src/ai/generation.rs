//! Generation execution shared by the synchronous and observable chat APIs.
use crate::storage::{
    Store,
    chat_runs::{ChatRun, ChatRunStopped},
};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{
    path::Path,
    time::{Duration, Instant},
};

mod draft;
#[cfg(test)]
mod tests;

// Only this process's workers are stopped on normal shutdown. An empty local
// registry never licenses recovery of another process's healthy lease.
type Workers = std::collections::HashMap<String, (std::path::PathBuf, String)>;
fn workers() -> &'static std::sync::Mutex<Workers> {
    static WORKERS: std::sync::OnceLock<std::sync::Mutex<Workers>> = std::sync::OnceLock::new();
    WORKERS.get_or_init(Default::default)
}
struct WorkerGuard(String);
impl Drop for WorkerGuard {
    fn drop(&mut self) {
        workers()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}

pub(crate) fn shutdown(path: &Path) -> Result<usize> {
    let registered = workers().lock().unwrap_or_else(|e| e.into_inner()).clone();
    if !registered.values().any(|(p, _)| p == path) {
        return Ok(0);
    }
    let until = Instant::now() + Duration::from_millis(500);
    // Existing registered workers already opened/migrated this database. Avoid
    // schema initialization (and its long busy wait) during bounded shutdown.
    let connection = rusqlite::Connection::open(path)?;
    connection.busy_timeout(Duration::from_millis(25))?;
    let store = Store {
        connection,
        path: path.to_owned(),
        provider_master: None,
        conversation_snapshot: None,
        chat_run_identity: None,
        prompt_bundle: Default::default(),
        captured_page_task: Default::default(),
    };
    for (id, (worker_path, owner)) in &registered {
        if worker_path != path || Instant::now() >= until {
            continue;
        }
        if store.check_chat_run_owner(id, owner).is_ok() {
            if let Some(run) = store.chat_run_metadata(id)? {
                let _ = store.cancel_chat_run(
                    &store.chat_run_conversation(&run.id).unwrap_or_default(),
                    id,
                );
            }
        }
    }
    loop {
        let remaining = workers()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|(p, _)| p == path)
            .count();
        if remaining == 0 || Instant::now() >= until {
            return Ok(remaining);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[derive(Clone)]
pub(crate) struct RunIdentity {
    pub id: String,
    pub owner: String,
    /// 本轮 turn 的开始时刻，用于墙钟兑底：进程被冻结再解冻后 tokio
    /// 计时器可能一次性过期或长期停摆，租约续租又是无条件续命，
    /// 没有墙钟上限的 run 会无限挂下去（issue 2026-10-31 手机实测）。
    pub started_at: std::time::Instant,
}

/// The database is the cancellation signal as well as the terminal arbiter. A
/// different process/connection can stop a worker without sharing a Dart flag.
/// 停止检查 + 租约节流续租。流式心跳每 25ms 调一次：[`Store::renew_chat_run_if_due`]
/// 内部只在剩余租约 < 4 分钟时才写库，高频调用不产生写放大，同时保证
/// 生成内的任意单个阻塞段（渠道 60s 超时、failover 串行）不会跨过租约
/// 终点被误回收（Android 端 11 渠道×60s 实际发生过，issue 2026-10-31）。
pub(crate) fn check(store: &Store) -> Result<()> {
    if let Some(run) = &store.chat_run_identity {
        // 墙钟兑底：单轮 turn 超过 10 分钟强制失败。正常生成几十秒内完成；
        // 能超过 10 分钟的只有进程冻结/计时器停摆这类病态路径。
        if run.started_at.elapsed() > std::time::Duration::from_secs(600) {
            crate::logging::log_always(&format!(
                "[generation] run={} 超过 10 分钟墙钟上限，强制失败",
                run.id
            ));
            return Err(anyhow::Error::from(ChatRunStopped));
        }
        ensure!(
            store.renew_chat_run_if_due(&run.id, &run.owner)?,
            ChatRunStopped
        );
    }
    Ok(())
}

pub(crate) fn event(store: &Store, kind: &str, payload: serde_json::Value) -> Result<()> {
    if let Some(run) = &store.chat_run_identity {
        store.append_chat_run_event(&run.id, &run.owner, kind, &payload)?;
    }
    Ok(())
}

pub(crate) fn pause(store: &Store, duration: Duration) -> Result<()> {
    let until = Instant::now() + duration;
    loop {
        check(store)?;
        let remaining = until.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        std::thread::sleep(remaining.min(Duration::from_millis(25)));
    }
}

fn finish_memory_receipts(
    store: &Store,
    request: &str,
    attempt: u32,
    succeeded: bool,
) -> Result<()> {
    store.connection.execute("UPDATE personal_memory_receipts SET outcome='unknown' WHERE access_kind='injected' AND attempt_id LIKE ?1 AND outcome='prepared'",[format!("{request}:%")])?;
    if succeeded {
        store.connection.execute("UPDATE personal_memory_receipts SET outcome='sent' WHERE access_kind='injected' AND attempt_id=?1",[format!("{request}:{attempt}")])?;
    }
    Ok(())
}

pub(crate) fn request(
    store: &Store,
    provider: &dyn super::provider::AiProvider,
    provider_name: &str,
    messages: Vec<super::memory::ContextMessage>,
    tools: Option<&[super::tool::ToolSpec]>,
) -> Result<super::provider::AiReply> {
    request_on_channel(store, provider, provider_name, messages, tools, None)
}

/// Derived-context requests share cancellation, budgeting and accounting, but
/// never reset or publish the user's answer draft.
pub(crate) fn auxiliary_request(
    store: &Store,
    provider: &dyn super::provider::AiProvider,
    provider_name: &str,
    messages: Vec<super::memory::ContextMessage>,
) -> Result<super::provider::AiReply> {
    tool_request(store, provider, provider_name, messages, "summarizing")
}

/// 工具内部发出的子请求（如合成工具的分批证据提取）：与摘要请求走同一条
/// 通道——共享取消、租约续期、预算与记账，不动用户可见的答复草稿。
/// `phase` 只是运行记录里的阶段名。
pub(crate) fn tool_request(
    store: &Store,
    provider: &dyn super::provider::AiProvider,
    provider_name: &str,
    messages: Vec<super::memory::ContextMessage>,
    phase: &str,
) -> Result<super::provider::AiReply> {
    event(store, "phase", json!({"phase":phase}))?;
    request_on_channel(store, provider, provider_name, messages, None, Some(phase))
}

/// `auxiliary_phase` 为 None 时是面向用户的答复请求（发布草稿）；有值时是
/// 派生请求，只记阶段名。
fn request_on_channel(
    store: &Store,
    provider: &dyn super::provider::AiProvider,
    provider_name: &str,
    messages: Vec<super::memory::ContextMessage>,
    tools: Option<&[super::tool::ToolSpec]>,
    auxiliary_phase: Option<&str>,
) -> Result<super::provider::AiReply> {
    let publish_draft = auxiliary_phase.is_none();
    check(store)?;
    let memory_context = messages.clone();
    let Some(run) = &store.chat_run_identity else {
        let request = uuid::Uuid::new_v4().to_string();
        let mut last_attempt = 0;
        let reply = provider.generate_observed(messages, tools, &mut |notification| {
            if let super::provider::ProviderEvent::Budget {
                attempt, report, ..
            } = notification
            {
                anyhow::ensure!(
                    super::memory::claims::current(store, &memory_context)?,
                    "记忆来源已变化，请重试以使用当前版本"
                );
                last_attempt = attempt;
                super::memory::claims::budget_receipts(
                    store,
                    &memory_context,
                    &request,
                    &request,
                    attempt,
                    report,
                )?;
            }
            Ok(())
        });
        finish_memory_receipts(store, &request, last_attempt, reply.is_ok())?;
        return reply;
    };
    store.renew_chat_run(&run.id, &run.owner)?;
    if publish_draft {
        event(store, "draft_reset", json!({}))?;
    }
    let (request, _) = store.start_chat_request(&run.id, &run.owner, provider_name, None)?;
    if let Some(phase) = auxiliary_phase {
        event(store, "phase", json!({"phase":phase}))?;
    }
    if let Some(bundle) = store.prompt_bundle.borrow().as_ref() {
        event(
            store,
            "request_prompts",
            json!({"request_id":request,"bundle_id":bundle}),
        )?;
    }
    let mut draft = draft::DraftBuffer::default();
    // usage 锚定：捕获发送前启发式对整个 payload 的最终估（Budget 事件），
    // 与真实 prompt_tokens 配对成「低估比」，后续同会话预算按其收紧。
    let last_estimate = std::sync::Arc::new(std::sync::Mutex::new(None::<usize>));
    let estimate_sink = std::sync::Arc::clone(&last_estimate);
    let mut last_memory_attempt = 0;
    let conversation = store
        .chat_run_conversation(&run.id)
        .context("chat_run_conversation_missing")?;
    let reply = provider.generate_observed(messages, tools, &mut |notification| {
        if let Err(error) = check(store) {
            while let Some(text) = draft.take_checkpoint(true) {
                let _ = store.flush_chat_run_checkpoint(&run.id, &run.owner, &text);
            }
            return Err(error);
        }
        match notification {
            super::provider::ProviderEvent::Poll => {}
            super::provider::ProviderEvent::TextDelta(delta) => {
                if publish_draft { draft.push(delta); }
            }
            super::provider::ProviderEvent::Budget { attempt, trigger, report } => {
                anyhow::ensure!(
                    super::memory::claims::current(store, &memory_context)?
                        && super::memory::history::context_current(store, &conversation, &memory_context)?,
                    "记忆或会话授权已变化，请重试以读取当前版本"
                );
                last_memory_attempt = attempt;
                super::memory::claims::budget_receipts(
                    store, &memory_context, &request, &run.id, attempt, report,
                )?;
                let est = report.input_tokens_after;
                *estimate_sink.lock().unwrap_or_else(|e| e.into_inner()) = Some(est);
                event(store, "request_budget", json!({"request_id":request,"attempt":attempt,"trigger":trigger,"report":report}))?;
            }
        }
        while let Some(text) = draft.take_checkpoint(false) {
            store.flush_chat_run_checkpoint(&run.id, &run.owner, &text)?;
        }
        Ok(())
    });
    finish_memory_receipts(store, &request, last_memory_attempt, reply.is_ok())?;
    while let Some(text) = draft.take_checkpoint(true) {
        store.flush_chat_run_checkpoint(&run.id, &run.owner, &text)?;
    }
    check(store)?;
    match &reply {
        Ok(reply) => {
            store.finish_chat_request(
                &run.id,
                &run.owner,
                &request,
                "completed",
                reply.model.as_deref(),
                reply
                    .usage
                    .as_ref()
                    .map(|u| (u.prompt_tokens, u.completion_tokens)),
                reply.usage.as_ref().and_then(|u| u.prompt_cached_tokens),
            )?;
            // usage 锚定（方案 C，进程内）：低估（真实 > 启发式）才记录，
            // 比率作为预算收紧系数；高估方向不记——宁高不低，低估漏
            // 放由 R4 上游拒绝 + 窗口自适应重试兕底，这里负责少让它发生。
            if let (Some(usage), Some(est)) = (
                reply.usage.as_ref(),
                *last_estimate.lock().unwrap_or_else(|e| e.into_inner()),
            ) {
                record_underestimate(
                    &store.chat_run_conversation(&run.id).unwrap_or_default(),
                    reply.model.as_deref().unwrap_or(""),
                    usage.prompt_tokens,
                    est,
                );
            }
        }
        Err(_) => {
            store.finish_chat_request(&run.id, &run.owner, &request, "failed", None, None, None)?;
        }
    }
    if !publish_draft {
        if let Ok(reply) = &reply {
            if let (Some(usage), Some(metadata)) = (&reply.usage, store.chat_run_metadata(&run.id)?)
            {
                store.record_token_usage(
                    Some(&metadata.conversation_id),
                    usage.prompt_tokens.min(i64::MAX as u64) as i64,
                    usage.completion_tokens.min(i64::MAX as u64) as i64,
                    usage.total_tokens.min(i64::MAX as u64) as i64,
                    reply.model.as_deref(),
                )?;
            }
        }
    }
    reply
}

/// 10-19 档案 P0-c：completed run 的摘要不可用降级前缀。挂在最终回复
/// 之首供用户直接看见（原因细节已在 summary_unavailable 事件与健康巡
/// 检里，不进对话内容）。
pub(crate) fn honest_summary_degradation(store: &Store, run_id: &str, content: String) -> String {
    let unavailable: i64 = store
        .connection
        .query_row(
            "SELECT COUNT(*) FROM chat_run_events WHERE run_id=?1 AND kind='summary_unavailable'",
            [run_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if unavailable > 0 {
        format!(
            "〔系统标注：本轮背景摘要不可用，模型没有获得较早历史的派生摘要；涉及旧事的细节请让它明确说明依据。〕\n\n{content}"
        )
    } else {
        content
    }
}

pub(crate) fn execute(
    store: &Store,
    run: &ChatRun,
    owner: &str,
    config: Option<super::ConversationConfig>,
) -> Result<String> {
    workers()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(run.id.clone(), (store.path.clone(), owner.into()));
    let _guard = WorkerGuard(run.id.clone());
    let result = (|| {
        crate::logging::log_always(&format!("[generation] execute run={} 开始生成", run.id));
        let bundle = store.capture_prompt_bundle("chat_run", &run.id)?;
        store.connection.execute(
            "UPDATE chat_runs SET prompt_bundle_id=?1 WHERE id=?2",
            rusqlite::params![bundle, run.id],
        )?;
        event(store, "prompt_bundle", json!({"bundle_id":bundle}))?;
        let mut snapshot = store.snapshot_for_input(&run.conversation_id, &run.input_message_id)?;
        *snapshot.prompt_bundle.borrow_mut() = Some(bundle);
        snapshot.validate_chat_run_context(&run.id, &run.conversation_id)?;
        snapshot.chat_run_identity = Some(RunIdentity {
            id: run.id.clone(),
            owner: owner.into(),
            started_at: std::time::Instant::now(),
        });
        super::conversation::generate_conversation_reply_core(
            &run.conversation_id,
            &snapshot,
            config,
        )
    })();
    match result {
        Ok(content) => {
            crate::logging::log_always(&format!(
                "[generation] run={} 完成，{} 字符",
                run.id,
                content.chars().count(),
            ));
            // 10-19 档案 P0-c：completed run 的降级声明走确定性前缀，
            // 不走 failure_notice（新通道，避免污染 2026-10-18 事故的
            // P1-A 失败指纹体系）。模型把 system 免责声明转述成「没有
            // 留存」正是当时的现状——前缀由装配层直接可见，不依赖转述。
            let content = honest_summary_degradation(store, &run.id, content);
            match store.finish_chat_run(&run.id, owner, "completed", Some(&content), None) {
                Ok(_) => {
                    // 对话影子校验预筛（迁移 54）：主回复落定后对当轮用户输入
                    // 做确定性关键词预筛，命中落 pending，交后台 worker 做 LLM
                    // 适用性判定。同步预筛毫秒级且内部吞错，不影响生成链路；
                    // 影子校验绝不改写主回复、不向对话注入内容。
                    if let Ok(Some(text)) = store.message_content(&run.input_message_id) {
                        store.screen_chat_message(
                            &run.conversation_id,
                            &run.input_message_id,
                            &text,
                        );
                    }
                    Ok(content)
                }
                Err(error) => {
                    let _ = store.finish_chat_run(
                        &run.id,
                        owner,
                        "failed",
                        None,
                        Some(("commit", "最终回复未提交；已保存的步骤保留，请检查运行状态")),
                    );
                    Err(error)
                }
            }
        }
        Err(error) => {
            crate::logging::log_always(&format!("[generation] run={} 失败：{error:#}", run.id));
            let stopped = error.downcast_ref::<ChatRunStopped>().is_some()
                || store
                    .chat_run(&run.id)?
                    .is_some_and(|run| run.status == "cancelling");
            let (kind, text) = if stopped {
                ("cancelled", "已停止；已提交的操作不会撤销")
            } else if error
                .downcast_ref::<super::budget::RequestBudgetError>()
                .is_some()
            {
                let text = "本轮要阅读与处理的参考资料较长，超出了当前模型的单轮上下文预算；输入和已完成步骤已保存。你可以尝试指定单篇知识页或重点拆解，或在设置中调大模型的上下文窗口";
                ("budget", text)
            } else {
                // Never persist raw provider bodies/URLs/arguments in diagnostics.
                (
                    "generation",
                    "生成失败；输入和已完成步骤保留，可重试此条输入",
                )
            };
            let _ = store.finish_chat_run(
                &run.id,
                owner,
                if stopped { "cancelled" } else { "failed" },
                None,
                Some((kind, text)),
            );
            // 事故 2026-10-18 P1-A/P1-B：失败不再沉默——在对话流里追加一条
            // 点名原请求与未兑现承诺的诚实失败消息（挂在原输入上，工具结果
            // 不进消息流）。放在终态之后独立写入：中途崩溃则退化为现状
            // （只有 failed 运行记录），不会反而把状态卡死。
            if !stopped {
                if let Ok(notice) =
                    super::conversation::failure_notice(store, &run.conversation_id, text)
                {
                    let _ = store.send_message_with_input(
                        &run.conversation_id,
                        "assistant",
                        &notice,
                        None,
                        Some(&run.input_message_id),
                    );
                }
            }
            Err(error)
        }
    }
}

pub(crate) fn generate_sync(
    conversation: &str,
    store: &Store,
    config: Option<super::ConversationConfig>,
) -> Result<String> {
    let input = store
        .list_messages(conversation)?
        .into_iter()
        .rev()
        .find(|m| m.role == "user")
        .context("请先保存用户输入")?;
    let owner = uuid::Uuid::new_v4().to_string();
    let run = store.create_chat_run(
        conversation,
        &input.id,
        &uuid::Uuid::new_v4().to_string(),
        &owner,
    )?;
    execute(store, &run, &owner, config)
}

pub(crate) fn start(path: &Path, conversation: &str, input: &str, key: &str) -> Result<ChatRun> {
    let store = Store::open(path)?;
    let owner = uuid::Uuid::new_v4().to_string();
    let run = store.create_chat_run(conversation, input, key, &owner)?;
    launch(path, store, run, owner)
}

pub(crate) fn schedule_input(
    path: &Path,
    conversation: &str,
    input: &str,
    dispatcher: &str,
) -> Result<Option<ChatRun>> {
    let store = Store::open(path)?;
    let owner = uuid::Uuid::new_v4().to_string();
    let Some(run) = store.schedule_chat_input(conversation, input, dispatcher, &owner)? else {
        return Ok(None);
    };
    launch(path, store, run, owner).map(Some)
}

pub(crate) fn dispatch_queued(
    path: &Path,
    conversation: &str,
    dispatcher: &str,
) -> Result<Option<ChatRun>> {
    let store = Store::open(path)?;
    let owner = uuid::Uuid::new_v4().to_string();
    let Some(run) = store.claim_next_chat_input(conversation, dispatcher, &owner)? else {
        return Ok(None);
    };
    launch(path, store, run, owner).map(Some)
}

fn launch(path: &Path, store: Store, run: ChatRun, owner: String) -> Result<ChatRun> {
    crate::logging::log_always(&format!(
        "[generation] launch run={} conversation={}",
        run.id, run.conversation_id
    ));
    // Re-delivery returns the existing run; it never starts a second executor.
    if store.check_chat_run_owner(&run.id, &owner).is_ok() {
        // Open before launching so connection failures can finalize via the
        // caller's live connection instead of leaving a silent preparing lease.
        let worker_store = match Store::open(path) {
            Ok(store) => store,
            Err(error) => {
                crate::logging::log_always(&format!("[generation] worker 库打开失败：{error:#}"));
                let _ = store.finish_chat_run(
                    &run.id,
                    &owner,
                    "failed",
                    None,
                    Some(("startup", "生成连接未能启动；输入已保存，可重试")),
                );
                return Err(error);
            }
        };
        let worker_run = run.clone();
        let worker_owner = owner.clone();
        workers()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(run.id.clone(), (path.to_owned(), owner.clone()));
        let spawned = std::thread::Builder::new()
            .name("chat-generation".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    execute(&worker_store, &worker_run, &worker_owner, None)
                }));
                if result.is_err() {
                    crate::logging::log_always("[generation] worker 线程 panic");
                    let _ = worker_store.finish_chat_run(
                        &worker_run.id,
                        &worker_owner,
                        "failed",
                        None,
                        Some(("interrupted", "生成意外中断；不会自动重放操作")),
                    );
                }
            });
        if let Err(error) = spawned {
            workers()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&run.id);
            let _ = store.finish_chat_run(
                &run.id,
                &owner,
                "failed",
                None,
                Some(("startup", "生成线程未能启动；输入已保存，可重试")),
            );
            return Err(error.into());
        }
    }
    Ok(run)
}

/// Tool identity and outcome are user-visible business data, not debug logs.
/// For local writes the caller joins this transaction, closing the effect/result
/// window; a crash before commit leaves only the durable tool_started event.
pub(crate) fn tool_result_payload(
    call: &super::tool::ToolCall,
    result: &super::tool::ToolResultMsg,
    policy: super::tool::ToolPolicy,
) -> serde_json::Value {
    json!({"call_id":call.id,"name":call.name,"success":result.success,
        "content":result.content,"outcome":if !result.success {"failed"} else if policy == super::tool::ToolPolicy::WriteConfirm {"proposal_ready"} else if policy == super::tool::ToolPolicy::WriteDirect {"executed"} else {"read"}})
}

#[cfg(test)]
#[cfg(test)]
#[path = "generation/honest_tests.rs"]
mod honest_tests;

#[path = "generation/underestimate.rs"]
mod underestimate;

use underestimate::record_underestimate;
pub(crate) use underestimate::usage_underestimate_ratio;
