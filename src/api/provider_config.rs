//! AI provider 配置 FRB 门面。

use super::*;

pub struct ProviderCapabilitiesDto {
    pub context_window: Option<i64>,
    pub input_limit: Option<i64>,
    pub output_limit: Option<i64>,
    pub reasoning_in_output: Option<bool>,
    pub source: String,
    pub reference: String,
    pub verified_at: String,
    pub expires_at: String,
}

pub fn save_provider_capabilities(
    provider_id: String,
    capabilities: Option<ProviderCapabilitiesDto>,
    revision_token: String,
) -> Result<()> {
    let store = Store::open(&crate::config::AppConfig::load()?.database_path)?;
    let transaction = store.begin_write_transaction()?;
    store.validate_provider_edit_token(&provider_id, Some(&revision_token))?;
    let config = store.provider_capability_config(&provider_id)?;
    if let Some(record) = capabilities {
        store.save_provider_capabilities(
            &config,
            &crate::ai::capacity::CapabilityRecord {
                context_window: record.context_window,
                input_limit: record.input_limit,
                output_limit: record.output_limit,
                reasoning_in_output: record.reasoning_in_output,
                source: record.source,
                reference: record.reference,
                verified_at: record.verified_at,
                expires_at: record.expires_at,
            },
        )?;
    } else {
        store.connection.execute(
            "DELETE FROM ai_provider_capabilities WHERE provider_id=?1",
            [&provider_id],
        )?;
    }
    if let Some(transaction) = transaction {
        transaction.commit()?;
    }
    Ok(())
}

pub fn get_provider_capabilities(provider_id: String) -> Result<Option<ProviderCapabilitiesDto>> {
    let store = Store::open(&crate::config::AppConfig::load()?.database_path)?;
    let config = store.provider_capability_config(&provider_id)?;
    Ok(store
        .provider_capabilities(&config)?
        .map(|record| ProviderCapabilitiesDto {
            context_window: record.context_window,
            input_limit: record.input_limit,
            output_limit: record.output_limit,
            reasoning_in_output: record.reasoning_in_output,
            source: record.source,
            reference: record.reference,
            verified_at: record.verified_at,
            expires_at: record.expires_at,
        }))
}

pub struct ProviderRequestDiagnosticDto {
    pub request_id: String,
    pub execution_id: String,
    pub run_id: Option<String>,
    pub provider_id: String,
    pub model: String,
    pub status: String,
    pub error_kind: Option<String>,
    pub started_at: i64,
    pub attempt: Option<i64>,
    pub attempt_status: Option<String>,
    pub trigger: Option<String>,
    pub budget_json: Option<String>,
    pub usage_json: Option<String>,
}

pub fn list_provider_request_diagnostics(
    provider_id: String,
) -> Result<Vec<ProviderRequestDiagnosticDto>> {
    let store = Store::open(&crate::config::AppConfig::load()?.database_path)?;
    let mut statement = store.connection.prepare("SELECT r.id,r.provider_id,r.model,r.status,r.error_kind,r.started_at,a.attempt,a.trigger,a.budget_json,a.usage_json,r.execution_id,r.run_id,a.status FROM ai_request_diagnostics r LEFT JOIN ai_request_attempts a ON a.request_id=r.id WHERE r.id IN (SELECT id FROM ai_request_diagnostics WHERE provider_id=?1 ORDER BY started_at DESC,id DESC LIMIT 100) ORDER BY r.started_at DESC,r.id DESC,a.attempt")?;
    Ok(statement
        .query_map([provider_id], |row| {
            Ok(ProviderRequestDiagnosticDto {
                request_id: row.get(0)?,
                provider_id: row.get(1)?,
                model: row.get(2)?,
                status: row.get(3)?,
                error_kind: row.get(4)?,
                started_at: row.get(5)?,
                attempt: row.get(6)?,
                trigger: row.get(7)?,
                budget_json: row.get(8)?,
                usage_json: row.get(9)?,
                execution_id: row.get(10)?,
                run_id: row.get(11)?,
                attempt_status: row.get(12)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub struct ContextBudgetPreferencesDto {
    pub trigger_percent: Option<i64>,
    pub history_target: Option<i64>,
    pub tool_result_limit: Option<i64>,
}

pub fn get_context_budget_preferences() -> Result<ContextBudgetPreferencesDto> {
    let store = Store::open(&crate::config::AppConfig::load()?.database_path)?;
    let settings = store.context_budget_settings()?;
    Ok(ContextBudgetPreferencesDto {
        trigger_percent: settings.trigger_percent,
        history_target: settings.history_target,
        tool_result_limit: settings.tool_result_limit,
    })
}

pub fn save_context_budget_preferences(preferences: ContextBudgetPreferencesDto) -> Result<()> {
    let store = Store::open(&crate::config::AppConfig::load()?.database_path)?;
    store.save_context_budget_settings(crate::ai::capacity::ContextBudgetSettings {
        trigger_percent: preferences.trigger_percent,
        history_target: preferences.history_target,
        tool_result_limit: preferences.tool_result_limit,
    })
}

pub fn local_credential_installation() -> Result<Option<String>> {
    let store = Store::open(&crate::config::AppConfig::load()?.database_path)?;
    if store.provider_keys_sealed()? {
        Ok(Some(store.local_vault_installation()?))
    } else {
        Ok(None)
    }
}

pub fn restore_local_credentials(
    installation: String,
    protected_revision: i64,
    key: Vec<u8>,
) -> Result<()> {
    let store = Store::open(&crate::config::AppConfig::load()?.database_path)?;
    let master = key
        .try_into()
        .map_err(|_| anyhow::anyhow!("local_credentials_key_invalid"))?;
    store.restore_local_credentials(&installation, protected_revision, master)?;
    crate::knowledge::background_query::wake(&store.path)
}

/// Get active AI provider info
pub fn get_ai_provider() -> Result<Option<String>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;

    if let Some(provider) = store.active_ai_provider_metadata()? {
        Ok(Some(format!("{} - {}", provider.model, provider.base_url)))
    } else {
        Ok(None)
    }
}

/// AI provider config DTO for Flutter settings page
#[derive(Clone, Debug)]
pub struct AiProviderConfigDto {
    pub id: String,
    pub name: String,
    pub provider_type: String,
    pub base_url: String,
    pub model: String,
    pub api_key_source: String,
    /// 明文密钥只在保存时上行；读取时不回传（用 has_api_key 判断是否已配置）
    pub api_key: String,
    /// 明文或可解密封存任一存在即 true；锁定态也能正确判定（只查存在性不解密）
    pub has_api_key: bool,
    pub is_active: bool,
    pub temperature: f64,
    pub max_tokens: Option<i64>,
    pub context_window: Option<i64>,
    /// Local edit basis captured with the displayed metadata; never refreshed on save.
    pub revision_token: Option<String>,
}

fn dto_from_active(
    store: &Store,
    p: crate::storage::AiProviderConfig,
) -> Result<AiProviderConfigDto> {
    let revision_token = Some(store.provider_edit_token(&p.id)?);
    Ok(AiProviderConfigDto {
        id: p.id,
        name: p.name,
        provider_type: p.provider_type,
        base_url: p.base_url,
        model: p.model,
        api_key_source: p.api_key_source,
        api_key: String::new(),
        // active_ai_provider_metadata 的 WHERE 已过滤「必须有 key」，恒 true。
        has_api_key: true,
        is_active: p.is_active,
        temperature: p.temperature,
        max_tokens: p.max_tokens,
        context_window: p.context_window,
        revision_token,
    })
}

/// Get the active AI provider full config (for settings page prefill)
pub fn get_ai_provider_config() -> Result<Option<AiProviderConfigDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;

    let tx = store.connection.unchecked_transaction()?;
    let result = store
        .active_ai_provider_metadata()?
        .map(|p| dto_from_active(&store, p))
        .transpose()?;
    tx.commit()?;
    Ok(result)
}

/// 列出全部 AI provider 配置（多配置，仅一个 is_active=true）
pub fn list_ai_provider_configs() -> Result<Vec<AiProviderConfigDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;

    let tx = store.connection.unchecked_transaction()?;
    let result = store
        .list_ai_provider_configs()?
        .into_iter()
        .map(|r| {
            let revision_token = Some(store.provider_edit_token(&r.id)?);
            Ok(AiProviderConfigDto {
                id: r.id,
                name: r.name,
                provider_type: r.provider_type,
                base_url: r.base_url,
                model: r.model,
                api_key_source: r.api_key_source,
                api_key: String::new(),
                has_api_key: r.has_api_key,
                is_active: r.is_active,
                temperature: r.temperature,
                max_tokens: r.max_tokens,
                context_window: r.context_window,
                revision_token,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    tx.commit()?;
    Ok(result)
}

/// 复制（duplicate）一个 AI provider 配置：字段连同 API Key 一起克隆到新
/// 配置，返回新 id。Key 明文只在 Rust 内解密并重新密封到新 id，不进 Dart/日志。
/// 新配置永不激活；名称接「X 副本」，撞名自动递增序号。
pub fn duplicate_ai_provider_config(id: String) -> Result<String> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    store.duplicate_ai_provider_config(&id)
}

/// 新增或编辑 AI provider 配置；返回配置 id。
/// provider.id 为空表示新建；api_key 传空串表示保留原 key 不变（新建则必填）。
pub fn save_ai_provider_config(provider: AiProviderConfigDto) -> Result<String> {
    if provider.name.trim().is_empty() {
        anyhow::bail!("配置名称不能为空");
    }
    if provider.base_url.trim().is_empty() || provider.model.trim().is_empty() {
        anyhow::bail!("base_url 和 model 均不能为空");
    }
    if provider.id.trim().is_empty() && provider.api_key.trim().is_empty() {
        anyhow::bail!("新建配置时必须填写 API Key");
    }
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;

    let id = if provider.id.trim().is_empty() {
        None
    } else {
        Some(provider.id.trim())
    };
    crate::ai::capacity::RequestCapacity::resolve(
        &provider.model,
        provider.context_window,
        provider.max_tokens,
    )?;
    let tx = rusqlite::Transaction::new_unchecked(
        &store.connection,
        rusqlite::TransactionBehavior::Immediate,
    )?;
    if let Some(id) = id {
        store.validate_provider_edit_token(id, provider.revision_token.as_deref())?;
    }
    let saved = store.save_ai_provider_config(
        id,
        provider.name.trim(),
        &provider.provider_type,
        provider.base_url.trim(),
        provider.model.trim(),
        provider.api_key.trim(),
        provider.temperature,
        provider.max_tokens,
    )?;
    store.save_provider_capacity(&saved, provider.context_window, provider.max_tokens)?;
    tx.commit()?;
    Ok(saved)
}

/// 将指定配置设为激活（唯一激活项）
pub fn set_active_ai_provider_config(id: String, revision_token: Option<String>) -> Result<()> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let tx = store.begin_write_transaction()?;
    store.validate_provider_edit_token(&id, revision_token.as_deref())?;
    store.set_active_ai_provider_config(&id)?;
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(())
}

/// 删除一个 AI provider 配置；若删除的是激活项，剩余第一条自动激活
pub fn delete_ai_provider_config(id: String, revision_token: Option<String>) -> Result<()> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let tx = store.begin_write_transaction()?;
    store.validate_provider_edit_token(&id, revision_token.as_deref())?;
    store.delete_ai_provider_config(&id)?;
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(())
}

/// Upsert the active AI provider config (settings page save)
pub fn update_ai_provider_config(base_url: String, model: String, api_key: String) -> Result<()> {
    if base_url.trim().is_empty() || model.trim().is_empty() || api_key.trim().is_empty() {
        anyhow::bail!("base_url、model 和 api_key 均不能为空");
    }
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    store.upsert_ai_provider_config(&base_url, &model, &api_key)?;
    Ok(())
}
