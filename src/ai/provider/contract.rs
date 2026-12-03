//! 公共契约：TokenUsage、AiReply、ProviderEvent 与 AiProvider trait。

use super::*;

#[derive(Debug, Clone, Default, Serialize)]
pub struct TokenUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    /// Provider 报告的前缀缓存命中 token 数（deepseek
    /// prompt_cache_hit_tokens / OpenAI cached_tokens）。None 表示渠道未报。
    pub prompt_cached_tokens: Option<u64>,
}

/// AI provider reply: content plus optional tool calls, usage and model metadata
#[derive(Debug, Clone)]
pub struct AiReply {
    /// 最终文本；若本轮回调了工具，则可能为空
    pub content: String,
    /// 原生 tool-calling：模型要求调用的工具列表（空 = 未调用）
    pub tool_calls: Vec<ToolCall>,
    pub model: Option<String>,
    pub usage: Option<TokenUsage>,
    pub reasoning_content: Option<String>,
    /// OpenAI 兼容接口的 `choices[0].finish_reason`（`stop` / `length` /
    /// `function_call` / `tool_calls`）。
    ///
    /// 用于区分正常结束、输出耗尽和声明调用工具却缺少调用内容的响应。
    /// `function_call` 也可能对应旧版合法调用，须先解析旧字段再诊断。
    /// 该字段和 usage 本身不能证明内容在哪一层丢失。
    pub finish_reason: Option<String>,
}

impl AiReply {
    /// 构造一个纯文本回复
    pub fn text(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            tool_calls: Vec::new(),
            model: None,
            usage: None,
            reasoning_content: None,
            finish_reason: None,
        }
    }
}

/// Distinct channels keep local diagnostics out of model prose and checkpoints.
#[derive(Debug)]
pub enum ProviderEvent<'a> {
    Poll,
    TextDelta(&'a str),
    Budget {
        attempt: u32,
        trigger: &'static str,
        report: &'a crate::ai::budget::BudgetReport,
    },
}

/// A pure, local request fit check supplied by the concrete provider.
pub type RequestFit<'a> = dyn Fn(&[ContextMessage]) -> Result<bool> + 'a;
pub type PrepareRequest<'a> = dyn Fn(&RequestFit<'_>) -> Result<Vec<ContextMessage>> + 'a;

/// AI provider trait for generating replies
pub trait AiProvider {
    fn tracks_attempts(&self) -> bool {
        false
    }
    fn request_budget_report(
        &self,
        _messages: &[ContextMessage],
        _tools: Option<&[ToolSpec]>,
    ) -> Result<Option<crate::ai::budget::BudgetReport>> {
        Ok(None)
    }

    /// 生成回复；`tools` 非空时走原生 tool-calling（服务端支持才生效）
    fn generate_reply_with_tools(
        &self,
        messages: Vec<ContextMessage>,
        tools: Option<&[ToolSpec]>,
    ) -> Result<AiReply>;

    /// Local preflight uses the same serialized envelope and estimator as send.
    /// Test/custom providers without a transport budget keep bounded task input.
    fn fits_request(&self, _messages: &[ContextMessage]) -> Result<bool> {
        Ok(true)
    }

    /// Rebuild task context for this candidate before any network request.
    fn generate_prepared(&self, prepare: &PrepareRequest<'_>) -> Result<AiReply> {
        let messages = prepare(&|messages| self.fits_request(messages))?;
        self.generate_reply(messages)
    }

    /// Visit verified concrete budgets without a network call. The strict
    /// event reader must never inherit the permissive legacy default fit.
    fn visit_request_budgets(
        &self,
        _visitor: &mut dyn FnMut(&RequestFit<'_>) -> Result<()>,
    ) -> Result<()> {
        Ok(())
    }

    fn generate_budgeted_prepared(&self, prepare: &PrepareRequest<'_>) -> Result<AiReply> {
        let mut available = false;
        self.visit_request_budgets(&mut |_| {
            available = true;
            Ok(())
        })?;
        anyhow::ensure!(available, "event_reading_provider_budget_unavailable");
        self.generate_prepared(prepare)
    }

    /// Observable generation. Providers without streaming still preserve request-boundary cancellation.
    fn generate_observed(
        &self,
        messages: Vec<ContextMessage>,
        tools: Option<&[ToolSpec]>,
        observer: &mut dyn FnMut(ProviderEvent<'_>) -> Result<()>,
    ) -> Result<AiReply> {
        observer(ProviderEvent::Poll)?;
        let reply = self.generate_reply_with_tools(messages, tools)?;
        observer(ProviderEvent::Poll)?;
        Ok(reply)
    }

    /// Conservative preflight for explicit task supplements. Unknown provider
    /// protocols retain the input in the queue rather than dropping context.
    fn accepts_supplement(
        &self,
        _messages: &[ContextMessage],
        _tools: Option<&[ToolSpec]>,
    ) -> Result<bool> {
        Ok(false)
    }

    /// 下一次请求还剩多少输入预算：返回 (估算 token 数, 计数口径所用的模型名)。
    /// 与真实发送用同一份序列化请求和估算器，供工具在返回大块内容之前按
    /// 余量裁剪。没有传输预算的测试/自定义 provider 返回 None，调用方按
    /// 不限制处理。
    fn input_headroom(
        &self,
        _messages: &[ContextMessage],
        _tools: Option<&[ToolSpec]>,
    ) -> Result<Option<(usize, String)>> {
        Ok(None)
    }

    /// Compact reversible request context before tools allocate their results.
    /// Custom providers with no transport budget keep their existing behavior.
    fn reserve_tool_results(
        &self,
        _messages: &mut Vec<ContextMessage>,
        _tools: Option<&[ToolSpec]>,
        _reserve: usize,
    ) -> Result<()> {
        Ok(())
    }

    /// 纯文本请求（不带 tools）
    fn generate_reply(&self, messages: Vec<ContextMessage>) -> Result<AiReply> {
        self.generate_reply_with_tools(messages, None)
    }
}
