use super::*;
use crate::{
    ai::capacity::CapabilityRecord,
    storage::{AiProviderConfig, Store},
};
use anyhow::ensure;

pub(super) struct DiagnosticProvider {
    store: Store,
    provider_id: String,
    configuration_token: String,
    model: String,
    metadata: Option<CapabilityRecord>,
    configured_window: Option<i64>,
    configured_output: Option<i64>,
    inner: Box<dyn AiProvider>,
}

impl DiagnosticProvider {
    pub(super) fn new(
        store: &Store,
        config: &AiProviderConfig,
        metadata: Option<CapabilityRecord>,
        inner: Box<dyn AiProvider>,
    ) -> Result<Self> {
        let mut connection = Store::open(&store.path)?;
        connection.chat_run_identity = store.chat_run_identity.clone();
        Ok(Self {
            store: connection,
            provider_id: config.id.clone(),
            configuration_token: store.provider_edit_token(&config.id)?,
            model: config.model.clone(),
            configured_window: config.context_window,
            configured_output: config.max_tokens,
            metadata,
            inner,
        })
    }

    fn current(&self, request: &str) -> Result<()> {
        crate::ai::generation::check(&self.store)?;
        let valid: bool = self.store.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM ai_request_diagnostics WHERE id=?1 AND status='running' AND lease_until>unixepoch())", [request], |row| row.get(0))?;
        ensure!(
            valid,
            crate::ai::generation::ExecutionLimit("模型请求已停止或租约失效，拒绝迟到结果")
        );
        Ok(())
    }

    fn annotate(&self, report: &mut crate::ai::budget::BudgetReport) {
        report.capabilities = self
            .metadata
            .as_ref()
            .map(|metadata| serde_json::to_value(metadata).expect("serializable capabilities"));
        report.configured_window = self.configured_window.map(|value| value as usize);
        report.configured_output_limit = self.configured_output.map(|value| value as usize);
        if self
            .metadata
            .as_ref()
            .is_some_and(|metadata| metadata.context_window.is_some())
        {
            report.capacity_source = "verified_metadata_and_configuration";
        }
    }

    fn validate_metadata(&self) -> Result<()> {
        ensure!(
            self.store.provider_edit_token(&self.provider_id)? == self.configuration_token,
            crate::ai::generation::ExecutionLimit("渠道配置或能力依据已变化，请重新开始任务")
        );
        if let Some(metadata) = &self.metadata {
            let config = self.store.provider_capability_config(&self.provider_id)?;
            let current = self.store.provider_capabilities(&config)?;
            ensure!(
                serde_json::to_value(current.as_ref())? == serde_json::to_value(Some(metadata))?,
                crate::ai::generation::ExecutionLimit("渠道能力依据已过期或变化，请重新开始任务")
            );
        }
        Ok(())
    }
}

impl AiProvider for DiagnosticProvider {
    fn tracks_attempts(&self) -> bool {
        true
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
        let scope = crate::ai::generation::ExecutionScope::enter(&self.store);
        crate::ai::generation::check(&self.store)?;
        self.validate_metadata()?;
        let request = uuid::Uuid::new_v4().to_string();
        {
            let transaction = self.store.begin_write_transaction()?;
            self.store.connection.execute("UPDATE ai_request_attempts SET status='interrupted' WHERE status='started' AND request_id IN (SELECT id FROM ai_request_diagnostics WHERE status='running' AND lease_until<=unixepoch())", [])?;
            self.store.connection.execute("UPDATE ai_request_diagnostics SET status='interrupted',error_kind='lease_expired',finished_at=unixepoch() WHERE status='running' AND lease_until<=unixepoch()", [])?;
            self.store.connection.execute("INSERT INTO ai_request_diagnostics(id,execution_id,run_id,provider_id,model,status,started_at,lease_until) VALUES(?1,?2,?3,?4,?5,'running',unixepoch(),unixepoch()+600)", rusqlite::params![request,scope.id(),self.store.chat_run_identity.as_ref().map(|run|&run.id),self.provider_id,self.model])?;
            if let Some(transaction) = transaction {
                transaction.commit()?;
            }
        }
        let mut last_attempt = 0;
        let mut estimate = None;
        let result = self.inner.generate_observed(messages, tools, &mut |event| {
            self.current(&request)?;
            if let ProviderEvent::Budget {attempt,trigger,report} = event {
                self.validate_metadata()?;
                if attempt != last_attempt {
                    if trigger == "upstream_context_window_rejection" { scope.recover()?; }
                    if report.outcome == "ready" { scope.reserve()?; }
                    let mut report = report.clone();
                    self.annotate(&mut report);
                    let transaction = self.store.begin_write_transaction()?;
                    self.store.connection.execute("UPDATE ai_request_attempts SET status='retried' WHERE request_id=?1 AND status='started'", [&request])?;
                    self.store.connection.execute("INSERT INTO ai_request_attempts(request_id,attempt,trigger,budget_json,status) VALUES(?1,?2,?3,?4,'started')", rusqlite::params![request,attempt,trigger,serde_json::to_string(&report)?])?;
                    if let Some(transaction) = transaction { transaction.commit()?; }
                    last_attempt = attempt;
                    estimate = Some(report.input_tokens_after);
                    return observer(ProviderEvent::Budget {attempt,trigger,report:&report});
                }
            }
            observer(event)
        });
        let usage = result
            .as_ref()
            .ok()
            .and_then(|reply| reply.usage.as_ref().map(|usage| (reply, usage)))
            .map(|(reply, usage)| -> Result<String> {
                let mut value = serde_json::to_value(usage)?;
                value["reported_model"] = serde_json::json!(reply.model);
                value["estimated_input"] = serde_json::json!(estimate);
                value["input_difference"] = serde_json::json!(
                    estimate.map(|estimate| usage.prompt_tokens as i128 - estimate as i128)
                );
                Ok(value.to_string())
            })
            .transpose()?;
        let transaction = self.store.begin_write_transaction()?;
        let result = result.and_then(|reply| {
            self.current(&request)?;
            self.validate_metadata()?;
            Ok(reply)
        });
        let (status, kind) = match &result {
            Ok(_) => ("completed", None),
            Err(error)
                if error.is::<crate::storage::chat_runs::ChatRunStopped>()
                    || error.is::<crate::knowledge::background_query::BackgroundQueryStopped>() =>
            {
                ("cancelled", Some("cancelled"))
            }
            Err(error) if error.is::<crate::ai::generation::ExecutionLimit>() => {
                ("stopped", Some("execution_limit"))
            }
            Err(error) if error.is::<crate::ai::budget::RequestBudgetError>() => {
                ("failed", Some("budget"))
            }
            Err(error) if error.is::<NativeToolsUnsupported>() => ("failed", Some("protocol")),
            Err(error)
                if error
                    .downcast_ref::<ProviderHttpError>()
                    .is_some_and(|error| matches!(error.0, 401 | 403)) =>
            {
                ("failed", Some("authentication"))
            }
            Err(error)
                if error
                    .downcast_ref::<ProviderHttpError>()
                    .is_some_and(|error| error.0 == 429) =>
            {
                ("failed", Some("rate_limit"))
            }
            Err(error) if error.is::<ProviderHttpError>() => ("failed", Some("http")),
            Err(error)
                if error
                    .downcast_ref::<reqwest::Error>()
                    .is_some_and(reqwest::Error::is_timeout) =>
            {
                ("failed", Some("timeout"))
            }
            Err(error) if error.is::<reqwest::Error>() => ("failed", Some("transport")),
            Err(error) if error.is::<serde_json::Error>() => ("failed", Some("response_format")),
            Err(_) => ("failed", Some("transport_or_response")),
        };
        let changed = self.store.connection.execute("UPDATE ai_request_diagnostics SET status=?2,error_kind=?3,finished_at=unixepoch() WHERE id=?1 AND status='running'", rusqlite::params![request,status,kind])?;
        if changed == 1 {
            self.store.connection.execute("UPDATE ai_request_attempts SET status=?3,usage_json=?4 WHERE request_id=?1 AND attempt=?2 AND status='started'", rusqlite::params![request,last_attempt,status,usage])?;
        }
        if changed == 0 && usage.is_some() {
            self.store.connection.execute("UPDATE ai_request_attempts SET usage_json=?3 WHERE request_id=?1 AND attempt=?2 AND usage_json IS NULL",rusqlite::params![request,last_attempt,usage])?;
        }
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        result
    }

    fn request_budget_report(
        &self,
        messages: &[ContextMessage],
        tools: Option<&[ToolSpec]>,
    ) -> Result<Option<crate::ai::budget::BudgetReport>> {
        let mut report = self.inner.request_budget_report(messages, tools)?;
        if let Some(report) = &mut report {
            self.annotate(report);
        }
        Ok(report)
    }
    fn fits_request(&self, messages: &[ContextMessage]) -> Result<bool> {
        self.inner.fits_request(messages)
    }
    fn visit_request_budgets(
        &self,
        visitor: &mut dyn FnMut(&RequestFit<'_>) -> Result<()>,
    ) -> Result<()> {
        self.inner.visit_request_budgets(visitor)
    }
    fn accepts_supplement(
        &self,
        messages: &[ContextMessage],
        tools: Option<&[ToolSpec]>,
    ) -> Result<bool> {
        self.inner.accepts_supplement(messages, tools)
    }
    fn input_headroom(
        &self,
        messages: &[ContextMessage],
        tools: Option<&[ToolSpec]>,
    ) -> Result<Option<(usize, String)>> {
        self.inner.input_headroom(messages, tools)
    }
    fn reserve_tool_results(
        &self,
        messages: &mut Vec<ContextMessage>,
        tools: Option<&[ToolSpec]>,
        reserve: usize,
    ) -> Result<()> {
        self.inner.reserve_tool_results(messages, tools, reserve)
    }
}

#[cfg(test)]
mod tests;
