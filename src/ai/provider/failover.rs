//! 后台 AI 渠道的顺序 failover 包装。
//!
//! 后台任务（知识消化、周期报告、洞察等）与主对话分流：它们只需要一个
//! `AiProvider`，但单个渠道的 5xx/429/网络错误不应让整条后台链路停摆。
//! 这里把「候选渠道 + 顺序尝试 + 记住上次成功者 + 失败渠道冷却」封装成
//! 一个 provider，调用方无需感知多渠道。

use super::*;
use crate::storage::Store;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

/// 失败渠道冷却状态（进程内）：连续失败次数与下次可试时间。
/// 指数退避 2→4→…→30 分钟封顶；成功即清零。只影响排序/跳过，
/// 所有渠道都冷却时仍然全试（不因为状态就让请求无路可走）。
struct CooldownState {
    consecutive_failures: u32,
    retry_after: std::time::Instant,
}

impl CooldownState {
    fn backoff(failures: u32) -> std::time::Duration {
        const BASE_SECS: u64 = 120;
        const MAX_SECS: u64 = 1800;
        let exp = BASE_SECS
            .saturating_mul(1u64 << failures.saturating_sub(1).min(4))
            .min(MAX_SECS);
        std::time::Duration::from_secs(exp)
    }

    fn record_failure(&mut self) {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        self.retry_after = std::time::Instant::now() + Self::backoff(self.consecutive_failures);
    }

    fn record_success(&mut self) {
        *self = CooldownState {
            consecutive_failures: 0,
            retry_after: std::time::Instant::now(),
        };
    }

    fn cooling(&self, now: std::time::Instant) -> bool {
        now < self.retry_after
    }
}

fn cooldown_slot() -> &'static Mutex<Vec<(String, CooldownState)>> {
    static SLOT: OnceLock<Mutex<Vec<(String, CooldownState)>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(Vec::new()))
}

#[cfg(test)]
pub(crate) fn reset_provider_cooldowns() {
    cooldown_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

fn cooling_provider(id: &str, now: std::time::Instant) -> bool {
    cooldown_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|(key, state)| key == id && state.cooling(now))
}

/// 主对话管线用的冷却查询（公开给 generate_pipeline 预扫）。
pub(crate) fn provider_in_cooldown(id: &str, now: std::time::Instant) -> bool {
    cooling_provider(id, now)
}

/// 主对话管线的成功落点：清零冷却。
pub(crate) fn record_channel_success(id: &str) {
    record_provider_success(id);
}

/// 主对话管线的失败落点：累积退避。by-design 只记渠道 id，
/// 不区分错误类别（鉴权失败也退避——换渠道就是唯一出路）。
pub(crate) fn record_channel_failure(id: &str) {
    record_provider_failure(id);
}

fn record_provider_failure(id: &str) {
    let mut slot = cooldown_slot().lock().unwrap_or_else(|e| e.into_inner());
    match slot.iter_mut().find(|(key, _)| key == id) {
        Some((_, state)) => state.record_failure(),
        None => slot.push((
            id.to_string(),
            CooldownState {
                consecutive_failures: 1,
                retry_after: std::time::Instant::now() + CooldownState::backoff(1),
            },
        )),
    }
}

fn record_provider_success(id: &str) {
    cooldown_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter_mut()
        .for_each(|(key, state)| {
            if key == id {
                state.record_success();
            }
        });
}

/// 一个候选渠道。`id` 用于记住上次成功者，`name` 只用于错误信息。
pub(crate) struct FailoverEntry {
    id: String,
    name: String,
    provider: Box<dyn AiProvider>,
}

impl FailoverEntry {
    pub(crate) fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        provider: Box<dyn AiProvider>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            provider,
        }
    }
}

/// 顺序 failover：任一渠道返回完整结果即返回；全部失败时汇总每个渠道的错误。
pub(crate) struct FailoverProvider {
    execution_path: Option<std::path::PathBuf>,
    entries: Vec<FailoverEntry>,
    /// 本链上次成功的下标。后台一个 tick 内多个任务复用同一条链，
    /// 从这里开始试可避免每个任务都先撞已知失败的渠道。
    preferred: AtomicUsize,
    validate_replies: bool,
    auxiliary_observed: bool,
}

#[derive(Debug)]
struct ObserverStopped(anyhow::Error);

impl std::fmt::Display for ObserverStopped {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl std::error::Error for ObserverStopped {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.0.as_ref())
    }
}

impl FailoverProvider {
    pub(crate) fn new(entries: Vec<FailoverEntry>) -> Self {
        Self {
            execution_path: None,
            entries,
            preferred: AtomicUsize::new(0),
            validate_replies: true,
            auxiliary_observed: false,
        }
    }

    fn try_each(
        &self,
        call: &mut dyn FnMut(&dyn AiProvider) -> Result<AiReply>,
    ) -> Result<AiReply> {
        let store = self
            .execution_path
            .as_ref()
            .map(|path| Store::open(path))
            .transpose()?;
        let _scope = store
            .as_ref()
            .map(crate::ai::generation::ExecutionScope::enter);
        let len = self.entries.len();
        anyhow::ensure!(len > 0, "没有可用的 AI provider");
        let (order, skipped) = self.attempt_order();
        let mut errors = Vec::with_capacity(len);
        let mut all_budget_errors = true;
        for index in order {
            let entry = &self.entries[index];
            match call(entry.provider.as_ref()) {
                Ok(reply) => {
                    if let Some(reason) = self
                        .validate_replies
                        .then(|| unusable_background_reply(&reply))
                        .flatten()
                    {
                        all_budget_errors = false;
                        crate::logging::log_always(&format!(
                            "[provider-failover] 后台渠道「{}」返回不可用响应，换下一个：{reason}",
                            entry.name
                        ));
                        record_provider_failure(&entry.id);
                        errors.push(format!("[{}] {reason}", entry.name));
                        continue;
                    }
                    self.preferred.store(index, Ordering::Relaxed);
                    record_provider_success(&entry.id);
                    remember_last_good(&entry.id);
                    return Ok(reply);
                }
                Err(error) => {
                    if error.is::<crate::ai::generation::ExecutionLimit>()
                        || error.is::<crate::storage::chat_runs::ChatRunStopped>()
                        || error.is::<crate::knowledge::background_query::BackgroundQueryStopped>()
                    {
                        return Err(error);
                    }
                    if error.chain().any(|cause| cause.is::<ObserverStopped>()) {
                        return Err(error);
                    }
                    // 渠道级错误（5xx/429/超时/鉴权/余额）都继续试下一个：
                    // 后台链路没有前台那样的用户可重试入口，能换就换。
                    crate::logging::log_always(&format!(
                        "[provider-failover] 后台渠道「{}」失败，换下一个：{error:#}",
                        entry.name
                    ));
                    if !error
                        .chain()
                        .any(|cause| cause.is::<crate::ai::budget::RequestBudgetError>())
                    {
                        record_provider_failure(&entry.id);
                    }
                    all_budget_errors &= error
                        .chain()
                        .any(|cause| cause.is::<crate::ai::budget::RequestBudgetError>());
                    errors.push(format!("[{}] {error:#}", entry.name));
                }
            }
        }
        errors.extend(skipped);
        if all_budget_errors && !errors.is_empty() {
            return Err(crate::ai::budget::RequestBudgetError(errors.join(" | ")).into());
        }
        anyhow::bail!("所有 AI provider 均失败：{}", errors.join(" | "))
    }
    pub(crate) fn with_store(mut self, store: &Store) -> Self {
        self.execution_path = Some(store.path.clone());
        self
    }
    fn preferred_entry(&self) -> Result<&FailoverEntry> {
        let len = self.entries.len();
        anyhow::ensure!(len > 0, "没有可用的 AI provider");
        let index = self.preferred.load(Ordering::Relaxed) % len;
        Ok(&self.entries[index])
    }

    /// 尝试顺序：跳过冷却中的渠道（记录冷却错误摘要）；若全部冷却则
    /// 照常全试（冷却只是优先级提示，不是熔断死锁）。
    fn attempt_order(&self) -> (Vec<usize>, Vec<String>) {
        let len = self.entries.len();
        if len == 0 {
            return (Vec::new(), Vec::new());
        }
        let start = self.preferred.load(Ordering::Relaxed) % len;
        let mut order = Vec::with_capacity(len);
        let mut skipped = Vec::new();
        let now = std::time::Instant::now();
        for offset in 0..len {
            let index = (start + offset) % len;
            let entry = &self.entries[index];
            if cooling_provider(&entry.id, now) {
                skipped.push(format!("[{}] 冷却中，跳过", entry.name));
                crate::logging::log_always(&format!(
                    "[provider-failover] 后台渠道「{}」冷却中，跳过",
                    entry.name
                ));
            } else {
                order.push(index);
            }
        }
        if order.is_empty() {
            // 全部在冷却：放弃跳过，按原顺序全试。
            order = (0..len).map(|offset| (start + offset) % len).collect();
            skipped.clear();
        }
        (order, skipped)
    }
}

/// 后台结构化调用只接受完整正文。空正文、只有推理、未执行的工具调用
/// 或输出被截断的 HTTP 200 都不是可用结果，必须换下一个渠道；否则
/// 调用方会把它当成合法 JSON 解析，并在 `EOF ... column 0` 处失败。
fn unusable_background_reply(reply: &AiReply) -> Option<String> {
    let reasoning_chars = reply
        .reasoning_content
        .as_ref()
        .map_or(0, |reasoning| reasoning.chars().count());
    if reply.finish_reason.as_deref() == Some("length") {
        return Some(format!(
            "响应达到输出上限（content {} 字，reasoning {} 字）",
            reply.content.chars().count(),
            reasoning_chars
        ));
    }
    if !reply.tool_calls.is_empty() {
        return Some(format!(
            "响应包含 {} 个未执行的工具调用",
            reply.tool_calls.len()
        ));
    }
    if reply.content.trim().is_empty() {
        return Some(format!(
            "响应为空（finish_reason={:?}，reasoning {} 字）",
            reply.finish_reason, reasoning_chars
        ));
    }
    None
}

impl AiProvider for FailoverProvider {
    fn tracks_attempts(&self) -> bool {
        self.entries
            .iter()
            .all(|entry| entry.provider.tracks_attempts())
    }
    fn request_budget_report(
        &self,
        messages: &[ContextMessage],
        tools: Option<&[ToolSpec]>,
    ) -> Result<Option<crate::ai::budget::BudgetReport>> {
        self.preferred_entry()?
            .provider
            .request_budget_report(messages, tools)
    }
    fn input_headroom(
        &self,
        messages: &[ContextMessage],
        tools: Option<&[ToolSpec]>,
    ) -> Result<Option<(usize, String)>> {
        if !self.auxiliary_observed {
            return Ok(None);
        }
        let (order, _) = self.attempt_order();
        let mut remaining = None;
        for index in order {
            if let Some(candidate) = self.entries[index]
                .provider
                .input_headroom(messages, tools)?
            {
                if remaining
                    .as_ref()
                    .is_none_or(|(tokens, _)| candidate.0 > *tokens)
                {
                    remaining = Some(candidate);
                }
            }
        }
        Ok(remaining)
    }

    fn visit_request_budgets(
        &self,
        visitor: &mut dyn FnMut(&RequestFit<'_>) -> Result<()>,
    ) -> Result<()> {
        let (order, _) = self.attempt_order();
        let mut visited = false;
        for index in order {
            self.entries[index]
                .provider
                .visit_request_budgets(&mut |fits| {
                    visited = true;
                    visitor(fits)
                })?;
        }
        anyhow::ensure!(visited, "event_reading_provider_budget_unavailable");
        Ok(())
    }

    fn generate_budgeted_prepared(&self, prepare: &PrepareRequest<'_>) -> Result<AiReply> {
        self.try_each(&mut |provider| provider.generate_budgeted_prepared(prepare))
    }

    fn generate_reply_with_tools(
        &self,
        messages: Vec<ContextMessage>,
        tools: Option<&[ToolSpec]>,
    ) -> Result<AiReply> {
        self.try_each(&mut |provider| provider.generate_reply_with_tools(messages.clone(), tools))
    }

    fn fits_request(&self, messages: &[ContextMessage]) -> Result<bool> {
        let (order, _) = self.attempt_order();
        for index in order {
            if self.entries[index]
                .provider
                .fits_request(messages)
                .unwrap_or(false)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn generate_prepared(&self, prepare: &PrepareRequest<'_>) -> Result<AiReply> {
        self.try_each(&mut |provider| provider.generate_prepared(prepare))
    }

    fn generate_observed(
        &self,
        messages: Vec<ContextMessage>,
        tools: Option<&[ToolSpec]>,
        observer: &mut dyn FnMut(ProviderEvent<'_>) -> Result<()>,
    ) -> Result<AiReply> {
        if self.auxiliary_observed {
            let mut next_attempt = 0u32;
            return self.try_each(&mut |provider| {
                provider.generate_observed(messages.clone(), tools, &mut |event| {
                    let event = match event {
                        ProviderEvent::TextDelta(_) => return Ok(()),
                        ProviderEvent::Budget {
                            trigger, report, ..
                        } => {
                            next_attempt = next_attempt.saturating_add(1);
                            ProviderEvent::Budget {
                                attempt: next_attempt,
                                trigger,
                                report,
                            }
                        }
                        event => event,
                    };
                    observer(event).map_err(|error| ObserverStopped(error).into())
                })
            });
        }
        // 后台链路只用非流式 `generate_reply`；这里保留首选渠道的流式
        // 语义，避免已经吐出半截文本后再换渠道造成重复/拼接。
        let entry = self.preferred_entry()?;
        entry.provider.generate_observed(messages, tools, observer)
    }

    fn accepts_supplement(
        &self,
        messages: &[ContextMessage],
        tools: Option<&[ToolSpec]>,
    ) -> Result<bool> {
        match self.preferred_entry() {
            Ok(entry) => entry.provider.accepts_supplement(messages, tools),
            Err(_) => Ok(false),
        }
    }
}

/// 构建「显式激活渠道优先、其余渠道兜底」的后台链。每个渠道保留自己的
/// 温度/输出上限；用于分析队列这类需要与主对话同渠道口径的调用方。
pub(crate) fn active_first_provider_chain(store: &Store) -> Result<Option<Box<dyn AiProvider>>> {
    configured_chain(store, Purpose::Standard)
}

pub(crate) fn knowledge_query_provider_chain(store: &Store) -> Result<Option<Box<dyn AiProvider>>> {
    configured_chain(store, Purpose::KnowledgeQuery)
}

// Translation must persist even rejected output before deciding to split it.
pub(crate) fn translation_provider_chain(store: &Store) -> Result<Option<Box<dyn AiProvider>>> {
    configured_chain(store, Purpose::Translation)
}

#[derive(Clone, Copy, PartialEq)]
enum Purpose {
    Standard,
    Translation,
    KnowledgeQuery,
}

fn configured_chain(store: &Store, purpose: Purpose) -> Result<Option<Box<dyn AiProvider>>> {
    let mut configs: Vec<_> = store
        .list_ai_provider_configs_for_runtime()?
        .into_iter()
        .filter(|c| {
            c.provider_type == "ollama"
                || c.provider_type == "openai-compatible" && !c.api_key.trim().is_empty()
        })
        .collect();
    if configs.is_empty() {
        return Ok(None);
    }
    // 稳定排序：显式激活渠道排最前，其余保持 runtime 顺序
    // （runtime 落点 > 手动排序 > 创建序）。
    configs.sort_by_key(|c| !c.is_active);
    let entries = configs
        .into_iter()
        .map(|config| {
            let capacity = crate::ai::capacity::RequestCapacity::for_config(&config)?;
            let query_output =
                crate::ai::budget::chat_output_for_window(&config.model, capacity.window);
            let output = config
                .max_tokens
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n > 0);
            let target = if purpose == Purpose::KnowledgeQuery {
                Some(query_output)
            } else if purpose == Purpose::Translation {
                output
            } else {
                None
            };
            let provider = configured_provider(store, &config, target)?;
            Ok(FailoverEntry::new(config.id, config.name, provider))
        })
        .collect::<Result<Vec<_>>>()?;
    let mut chain = FailoverProvider::new(entries).with_store(store);
    chain.validate_replies = purpose != Purpose::Translation;
    chain.auxiliary_observed = purpose == Purpose::KnowledgeQuery;
    Ok(Some(Box::new(chain)))
}

fn last_good_slot() -> &'static Mutex<Option<String>> {
    static SLOT: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

/// 上次成功的后台渠道 id。用于下一次 tick 把它排到最前，避免每轮都先撞
/// 已知失败的渠道（进程重启后回到数据库排序，最坏多试一次）。
pub(crate) fn last_good_background_provider() -> Option<String> {
    last_good_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

fn remember_last_good(id: &str) {
    *last_good_slot().lock().unwrap_or_else(|e| e.into_inner()) = Some(id.to_string());
}

#[cfg(test)]
pub(crate) fn reset_last_good_background_provider() {
    *last_good_slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// cooldown 槽是进程级全局状态；并行测试用这把锁串行化，
    /// 避免 A 测试的 reset 清掉 B 测试刚记的失败。
    static COOLDOWN_TEST_LOCK: Mutex<()> = Mutex::new(());

    struct ScriptedProvider {
        result: Mutex<Option<Result<AiReply>>>,
    }

    impl ScriptedProvider {
        fn ok(content: &str) -> Self {
            Self {
                result: Mutex::new(Some(Ok(AiReply::text(content)))),
            }
        }

        fn err(message: &str) -> Self {
            Self {
                result: Mutex::new(Some(Err(anyhow::anyhow!(message.to_string())))),
            }
        }

        fn reply(reply: AiReply) -> Self {
            Self {
                result: Mutex::new(Some(Ok(reply))),
            }
        }
    }

    impl AiProvider for ScriptedProvider {
        fn generate_reply_with_tools(
            &self,
            _messages: Vec<ContextMessage>,
            _tools: Option<&[ToolSpec]>,
        ) -> Result<AiReply> {
            self.result
                .lock()
                .unwrap()
                .take()
                .expect("scripted provider called more than once")
        }
    }

    struct ObservedFixture {
        reply: ScriptedProvider,
        headroom: usize,
        attempts: u32,
    }

    impl AiProvider for ObservedFixture {
        fn input_headroom(
            &self,
            _: &[ContextMessage],
            _: Option<&[ToolSpec]>,
        ) -> Result<Option<(usize, String)>> {
            Ok(Some((self.headroom, "fixture".into())))
        }

        fn generate_reply_with_tools(
            &self,
            messages: Vec<ContextMessage>,
            tools: Option<&[ToolSpec]>,
        ) -> Result<AiReply> {
            self.reply.generate_reply_with_tools(messages, tools)
        }

        fn generate_observed(
            &self,
            messages: Vec<ContextMessage>,
            tools: Option<&[ToolSpec]>,
            observer: &mut dyn FnMut(ProviderEvent<'_>) -> Result<()>,
        ) -> Result<AiReply> {
            let mut request = serde_json::json!({"messages":[]});
            let (_, report) = crate::ai::budget::RequestPolicies::from_context(&[]).fit_reported(
                "fixture",
                &mut request,
                32768,
                1024,
            );
            for attempt in 1..=self.attempts {
                observer(ProviderEvent::Poll)?;
                observer(ProviderEvent::Budget {
                    attempt,
                    trigger: "initial",
                    report: &report,
                })?;
                observer(ProviderEvent::TextDelta("uncommitted partial"))?;
            }
            self.reply.generate_reply_with_tools(messages, tools)
        }
    }

    #[test]
    fn auxiliary_stream_failover_keeps_each_attempt_budget_and_discards_partial_text() {
        let _guard = COOLDOWN_TEST_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        reset_provider_cooldowns();
        let mut chain = FailoverProvider::new(vec![
            FailoverEntry::new(
                "aux-bad",
                "aux-bad",
                Box::new(ObservedFixture {
                    reply: ScriptedProvider::err("stream disconnected"),
                    headroom: 9000,
                    attempts: 2,
                }),
            ),
            FailoverEntry::new(
                "aux-good",
                "aux-good",
                Box::new(ObservedFixture {
                    reply: ScriptedProvider::ok("complete"),
                    headroom: 3000,
                    attempts: 1,
                }),
            ),
        ]);
        chain.auxiliary_observed = true;
        assert_eq!(
            chain.input_headroom(&[], None).unwrap(),
            Some((9000, "fixture".into()))
        );
        let mut attempts = vec![];
        let reply = chain
            .generate_observed(vec![], None, &mut |event| {
                match event {
                    ProviderEvent::Budget { attempt, .. } => attempts.push(attempt),
                    ProviderEvent::TextDelta(_) => panic!("auxiliary partial text escaped"),
                    _ => {}
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(reply.content, "complete");
        assert_eq!(attempts, vec![1, 2, 3]);
        assert_eq!(chain.preferred.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn auxiliary_observer_stop_does_not_send_to_another_channel_or_cool_the_provider() {
        let _guard = COOLDOWN_TEST_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        reset_provider_cooldowns();
        let mut chain = FailoverProvider::new(vec![
            FailoverEntry::new(
                "aux-stop",
                "aux-stop",
                Box::new(ObservedFixture {
                    reply: ScriptedProvider::ok("unused"),
                    headroom: 3000,
                    attempts: 1,
                }),
            ),
            FailoverEntry::new(
                "aux-unused",
                "aux-unused",
                Box::new(ScriptedProvider::ok("untouched")),
            ),
        ]);
        chain.auxiliary_observed = true;
        let error = chain
            .generate_observed(vec![], None, &mut |event| {
                if matches!(event, ProviderEvent::Budget { .. }) {
                    return Err(crate::ai::budget::RequestBudgetError(
                        "task budget exhausted".into(),
                    )
                    .into());
                }
                Ok(())
            })
            .unwrap_err();
        assert!(
            error
                .chain()
                .any(|cause| cause.is::<crate::ai::budget::RequestBudgetError>())
        );
        assert!(!provider_in_cooldown("aux-stop", std::time::Instant::now()));
        assert_eq!(
            chain.entries[1]
                .provider
                .generate_reply(vec![])
                .unwrap()
                .content,
            "untouched"
        );
    }

    #[test]
    fn foreground_observed_stream_keeps_its_partial_text_and_never_switches_channels() {
        let _guard = COOLDOWN_TEST_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let chain = FailoverProvider::new(vec![
            FailoverEntry::new(
                "foreground-bad",
                "foreground-bad",
                Box::new(ObservedFixture {
                    reply: ScriptedProvider::err("stream disconnected"),
                    headroom: 3000,
                    attempts: 1,
                }),
            ),
            FailoverEntry::new(
                "foreground-unused",
                "foreground-unused",
                Box::new(ScriptedProvider::ok("untouched")),
            ),
        ]);
        let mut partial = String::new();
        assert!(
            chain
                .generate_observed(vec![], None, &mut |event| {
                    if let ProviderEvent::TextDelta(text) = event {
                        partial.push_str(text);
                    }
                    Ok(())
                })
                .is_err()
        );
        assert_eq!(partial, "uncommitted partial");
        assert!(chain.input_headroom(&[], None).unwrap().is_none());
        assert_eq!(
            chain.entries[1]
                .provider
                .generate_reply(vec![])
                .unwrap()
                .content,
            "untouched"
        );
    }

    #[test]
    fn local_preparation_budget_failure_does_not_cool_a_healthy_channel() {
        let _guard = COOLDOWN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_provider_cooldowns();
        let id = "budget-probe-healthy";
        let chain = FailoverProvider::new(vec![FailoverEntry::new(
            id,
            id,
            Box::new(ScriptedProvider::ok("ok")),
        )]);
        let error = chain
            .generate_prepared(&|_| {
                Err(crate::ai::budget::RequestBudgetError("required input too large".into()).into())
            })
            .unwrap_err();
        assert!(error.is::<crate::ai::budget::RequestBudgetError>());
        assert!(!provider_in_cooldown(id, std::time::Instant::now()));
        assert_eq!(chain.generate_reply(Vec::new()).unwrap().content, "ok");
    }

    #[test]
    fn translation_chain_exposes_paid_truncated_reply_for_persistence() {
        let mut chain = FailoverProvider::new(vec![FailoverEntry::new(
            "translation-partial",
            "translation-partial",
            Box::new(ScriptedProvider::reply(AiReply {
                finish_reason: Some("length".into()),
                ..AiReply::text("paid partial")
            })),
        )]);
        chain.validate_replies = false;
        let reply = chain.generate_reply(Vec::new()).unwrap();
        assert_eq!(reply.content, "paid partial");
        assert_eq!(reply.finish_reason.as_deref(), Some("length"));
    }

    #[test]
    fn tries_next_provider_after_failure() {
        let _guard = COOLDOWN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_last_good_background_provider();
        reset_provider_cooldowns();
        let chain = FailoverProvider::new(vec![
            FailoverEntry::new("bad", "bad", Box::new(ScriptedProvider::err("503"))),
            FailoverEntry::new("good", "good", Box::new(ScriptedProvider::ok("ok"))),
        ]);

        let reply = chain
            .generate_reply_with_tools(Vec::new(), None)
            .expect("second provider should succeed");

        assert_eq!(reply.content, "ok");
        assert_eq!(last_good_background_provider().as_deref(), Some("good"));
    }

    #[test]
    fn skips_empty_and_truncated_replies() {
        let _guard = COOLDOWN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_last_good_background_provider();
        reset_provider_cooldowns();
        let chain = FailoverProvider::new(vec![
            FailoverEntry::new(
                "empty",
                "empty",
                Box::new(ScriptedProvider::reply(AiReply::text(""))),
            ),
            FailoverEntry::new(
                "truncated",
                "truncated",
                Box::new(ScriptedProvider::reply(AiReply {
                    content: "{\"title\":".into(),
                    finish_reason: Some("length".into()),
                    ..AiReply::text("")
                })),
            ),
            FailoverEntry::new(
                "tools",
                "tools",
                Box::new(ScriptedProvider::reply(AiReply {
                    tool_calls: vec![crate::ai::tool::ToolCall::new(
                        "search",
                        serde_json::json!({}),
                    )],
                    ..AiReply::text("")
                })),
            ),
            FailoverEntry::new("good", "good", Box::new(ScriptedProvider::ok("ok"))),
        ]);

        let reply = chain
            .generate_reply_with_tools(Vec::new(), None)
            .expect("fourth provider should succeed");

        assert_eq!(reply.content, "ok");
        assert_eq!(last_good_background_provider().as_deref(), Some("good"));
    }

    struct RecordingProvider {
        name: &'static str,
        ok: bool,
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl AiProvider for RecordingProvider {
        fn generate_reply_with_tools(
            &self,
            _messages: Vec<ContextMessage>,
            _tools: Option<&[ToolSpec]>,
        ) -> Result<AiReply> {
            self.calls.lock().unwrap().push(self.name.to_string());
            if self.ok {
                Ok(AiReply::text(self.name))
            } else {
                anyhow::bail!("503")
            }
        }
    }

    #[test]
    fn reuses_successful_provider_for_next_call() {
        let _guard = COOLDOWN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_last_good_background_provider();
        reset_provider_cooldowns();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let chain = FailoverProvider::new(vec![
            FailoverEntry::new(
                "bad",
                "bad",
                Box::new(RecordingProvider {
                    name: "bad",
                    ok: false,
                    calls: calls.clone(),
                }),
            ),
            FailoverEntry::new(
                "good",
                "good",
                Box::new(RecordingProvider {
                    name: "good",
                    ok: true,
                    calls: calls.clone(),
                }),
            ),
        ]);

        chain.generate_reply_with_tools(Vec::new(), None).unwrap();
        chain.generate_reply_with_tools(Vec::new(), None).unwrap();

        assert_eq!(
            calls.lock().unwrap().as_slice(),
            ["bad", "good", "good"],
            "second call should start with the provider that succeeded"
        );
    }

    #[test]
    fn reports_every_provider_when_all_fail() {
        let _guard = COOLDOWN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_last_good_background_provider();
        reset_provider_cooldowns();
        let chain = FailoverProvider::new(vec![
            FailoverEntry::new("first", "first", Box::new(ScriptedProvider::err("503"))),
            FailoverEntry::new("second", "second", Box::new(ScriptedProvider::err("429"))),
        ]);

        let error = chain
            .generate_reply_with_tools(Vec::new(), None)
            .expect_err("all providers should fail")
            .to_string();

        assert!(error.contains("[first]"));
        assert!(error.contains("[second]"));
        assert!(error.contains("503"));
        assert!(error.contains("429"));
    }

    #[test]
    fn failure_puts_provider_into_cooldown_and_next_call_skips_it() {
        let _guard = COOLDOWN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_last_good_background_provider();
        reset_provider_cooldowns();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let chain = FailoverProvider::new(vec![
            FailoverEntry::new(
                "bad",
                "bad",
                Box::new(RecordingProvider {
                    name: "bad",
                    ok: false,
                    calls: calls.clone(),
                }),
            ),
            FailoverEntry::new(
                "good",
                "good",
                Box::new(RecordingProvider {
                    name: "good",
                    ok: true,
                    calls: calls.clone(),
                }),
            ),
        ]);

        chain.generate_reply_with_tools(Vec::new(), None).unwrap();
        chain.generate_reply_with_tools(Vec::new(), None).unwrap();

        assert_eq!(
            calls.lock().unwrap().as_slice(),
            ["bad", "good", "good"],
            "cooled-down provider must not be retried on the next call"
        );
        assert!(provider_in_cooldown("bad", std::time::Instant::now()));
        assert!(!provider_in_cooldown("good", std::time::Instant::now()));
    }

    #[test]
    fn success_clears_cooldown() {
        let _guard = COOLDOWN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_last_good_background_provider();
        reset_provider_cooldowns();
        record_provider_failure("flaky");
        assert!(provider_in_cooldown("flaky", std::time::Instant::now()));
        record_provider_success("flaky");
        assert!(!provider_in_cooldown("flaky", std::time::Instant::now()));
    }

    #[test]
    fn all_cooled_down_still_tries_every_provider() {
        let _guard = COOLDOWN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_last_good_background_provider();
        reset_provider_cooldowns();
        record_provider_failure("a");
        record_provider_failure("b");
        let chain = FailoverProvider::new(vec![
            FailoverEntry::new("a", "a", Box::new(ScriptedProvider::err("503"))),
            FailoverEntry::new("b", "b", Box::new(ScriptedProvider::ok("recovered"))),
        ]);

        let reply = chain
            .generate_reply_with_tools(Vec::new(), None)
            .expect("all-cooled chain must still attempt every provider");
        assert_eq!(reply.content, "recovered");
    }

    #[test]
    fn cooldown_backoff_grows_and_caps() {
        let first = CooldownState::backoff(1);
        let second = CooldownState::backoff(2);
        let huge = CooldownState::backoff(40);
        assert_eq!(first, std::time::Duration::from_secs(120));
        assert_eq!(second, std::time::Duration::from_secs(240));
        assert_eq!(huge, std::time::Duration::from_secs(1800));
    }
}
