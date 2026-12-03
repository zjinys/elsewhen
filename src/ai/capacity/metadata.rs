use super::*;
use crate::storage::{AiProviderConfig, Store};
use rusqlite::OptionalExtension;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CapabilityRecord {
    pub context_window: Option<i64>,
    pub input_limit: Option<i64>,
    pub output_limit: Option<i64>,
    pub reasoning_in_output: Option<bool>,
    pub source: String,
    pub reference: String,
    pub verified_at: String,
    pub expires_at: String,
}

fn basis(config: &AiProviderConfig) -> String {
    crate::storage::knowledge::content_hash(
        &serde_json::json!([config.provider_type, config.base_url, config.model]).to_string(),
    )
}

impl Store {
    pub(crate) fn provider_capability_config(&self, id: &str) -> Result<AiProviderConfig> {
        let row = self
            .list_ai_provider_configs()?
            .into_iter()
            .find(|row| row.id == id)
            .ok_or_else(|| anyhow::anyhow!("渠道不存在"))?;
        Ok(AiProviderConfig {
            id: row.id,
            name: row.name,
            provider_type: row.provider_type,
            base_url: row.base_url,
            model: row.model,
            api_key_source: row.api_key_source,
            api_key: String::new(),
            is_active: row.is_active,
            temperature: row.temperature,
            max_tokens: row.max_tokens,
            context_window: row.context_window,
        })
    }
    pub(crate) fn save_provider_capabilities(
        &self,
        config: &AiProviderConfig,
        record: &CapabilityRecord,
    ) -> Result<()> {
        ensure!(
            matches!(
                record.source.as_str(),
                "provider_reported" | "verified_documentation"
            ),
            "能力来源必须是渠道报告或已核实文档"
        );
        ensure!(!record.reference.trim().is_empty(), "能力依据不能为空");
        let verified = chrono::DateTime::parse_from_rfc3339(&record.verified_at)?;
        let expires = chrono::DateTime::parse_from_rfc3339(&record.expires_at)?;
        ensure!(
            verified <= chrono::Utc::now() && expires > chrono::Utc::now() && expires > verified,
            "能力记录时间无效"
        );
        for value in [
            record.context_window,
            record.input_limit,
            record.output_limit,
        ]
        .into_iter()
        .flatten()
        {
            ensure!(value > 0 && value <= u32::MAX as i64, "能力限额无效");
        }
        ensure!(
            [
                record.context_window,
                record.input_limit,
                record.output_limit
            ]
            .iter()
            .any(Option::is_some),
            "能力限额全部未知"
        );
        if let Some(window) = record.context_window {
            ensure!(
                record.input_limit.is_none_or(|value| value <= window)
                    && record.output_limit.is_none_or(|value| value < window),
                "能力限额与总窗口冲突"
            );
        }
        self.connection.execute(
            "INSERT INTO ai_provider_capabilities(provider_id,basis,context_window,input_limit,output_limit,reasoning_in_output,source,reference,verified_at,expires_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10) ON CONFLICT(provider_id) DO UPDATE SET basis=excluded.basis,context_window=excluded.context_window,input_limit=excluded.input_limit,output_limit=excluded.output_limit,reasoning_in_output=excluded.reasoning_in_output,source=excluded.source,reference=excluded.reference,verified_at=excluded.verified_at,expires_at=excluded.expires_at",
            rusqlite::params![config.id,basis(config),record.context_window,record.input_limit,record.output_limit,record.reasoning_in_output,record.source,record.reference,verified.to_utc().to_rfc3339(),expires.to_utc().to_rfc3339()],
        )?;
        Ok(())
    }

    pub(crate) fn provider_capabilities(
        &self,
        config: &AiProviderConfig,
    ) -> Result<Option<CapabilityRecord>> {
        Ok(self.connection.query_row(
            "SELECT context_window,input_limit,output_limit,reasoning_in_output,source,reference,verified_at,expires_at FROM ai_provider_capabilities WHERE provider_id=?1 AND basis=?2 AND expires_at>?3",
            rusqlite::params![config.id,basis(config),chrono::Utc::now().to_rfc3339()],
            |row| Ok(CapabilityRecord { context_window:row.get(0)?,input_limit:row.get(1)?,output_limit:row.get(2)?,reasoning_in_output:row.get(3)?,source:row.get(4)?,reference:row.get(5)?,verified_at:row.get(6)?,expires_at:row.get(7)? }),
        ).optional()?)
    }
}

impl RequestCapacity {
    pub(crate) fn with_metadata(mut self, record: Option<&CapabilityRecord>) -> Result<Self> {
        if let Some(record) = record {
            ensure!(
                record.reasoning_in_output != Some(false),
                "渠道推理 token 不受输出上限约束；当前传输无法保证推理预留，请使用支持总输出上限的渠道"
            );
            if let Some(window) = record.context_window {
                self.window = if self.source == CapacitySource::UnknownFallback {
                    window as usize
                } else {
                    self.window.min(window as usize)
                };
            }
            self.input_limit = record.input_limit.map(|value| value as usize);
            if let Some(output) = record.output_limit {
                self.output_limit = Some(
                    self.output_limit
                        .map_or(output as usize, |limit| limit.min(output as usize)),
                );
            }
            if let Some(output) = self.output_limit {
                super::super::budget::input_limit(self.window, output)?;
            }
        }
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::{memory::ContextMessage, provider::configured_provider};

    #[test]
    fn verified_limits_survive_reopen_and_constrain_both_transports_without_guessing() {
        let path =
            std::env::temp_dir().join(format!("capacity-metadata-{}.db", uuid::Uuid::new_v4()));
        let store = Store::open(&path).unwrap();
        for kind in ["openai-compatible", "ollama"] {
            let id = store
                .save_ai_provider_config(
                    None,
                    kind,
                    kind,
                    "http://127.0.0.1:1",
                    "unknown-model",
                    "fixture-key",
                    0.1,
                    None,
                )
                .unwrap();
            let config = store.provider_capability_config(&id).unwrap();
            let record = CapabilityRecord {
                context_window: Some(65536),
                input_limit: Some(1024),
                output_limit: Some(512),
                reasoning_in_output: None,
                source: "verified_documentation".into(),
                reference: "isolated-fixture:model-v1".into(),
                verified_at: chrono::Utc::now().to_rfc3339(),
                expires_at: (chrono::Utc::now() + chrono::Duration::days(1)).to_rfc3339(),
            };
            store.save_provider_capabilities(&config, &record).unwrap();
            let reopened = Store::open(&path).unwrap();
            let provider = configured_provider(&reopened, &config, None).unwrap();
            let report = provider
                .request_budget_report(&[ContextMessage::new("user", "hello")], None)
                .unwrap()
                .unwrap();
            assert_eq!(report.window, 65536);
            assert_eq!(report.input_limit, Some(1024));
            assert_eq!(report.output_reserve, 512);
            assert_eq!(report.configured_window, None);
            assert_eq!(
                report.capacity_source,
                "verified_metadata_and_configuration"
            );
            assert!(report.capabilities.unwrap()["reasoning_in_output"].is_null());
            let error = provider
                .generate_reply(vec![ContextMessage::new(
                    "user",
                    "large material ".repeat(1000),
                )])
                .unwrap_err();
            assert!(error.is::<crate::ai::budget::RequestBudgetError>());
            let mut changed = config.clone();
            changed.model = "other-model".into();
            assert!(reopened.provider_capabilities(&changed).unwrap().is_none());
            changed = config.clone();
            changed.base_url = "http://other-channel".into();
            assert!(reopened.provider_capabilities(&changed).unwrap().is_none());
            store.connection.execute("UPDATE ai_provider_capabilities SET expires_at='2000-01-01T00:00:00+00:00' WHERE provider_id=?1",[&id]).unwrap();
            assert!(reopened.provider_capabilities(&config).unwrap().is_none());
            assert!(
                provider
                    .generate_reply(vec![ContextMessage::new("user", "hello")])
                    .unwrap_err()
                    .is::<crate::ai::generation::ExecutionLimit>()
            );
            let fallback = configured_provider(&reopened, &config, None)
                .unwrap()
                .request_budget_report(&[ContextMessage::new("user", "hello")], None)
                .unwrap()
                .unwrap();
            assert_eq!(fallback.capacity_source, "unknown_fallback");
            assert_eq!(fallback.window, UNKNOWN_WINDOW);
            let mut invalid = record.clone();
            invalid.reasoning_in_output = Some(false);
            assert!(
                RequestCapacity::for_config(&config)
                    .unwrap()
                    .with_metadata(Some(&invalid))
                    .is_err()
            );
            invalid = record.clone();
            invalid.source = "model_name_guess".into();
            assert!(store.save_provider_capabilities(&config, &invalid).is_err());
            invalid = record.clone();
            invalid.input_limit = Some(-1);
            assert!(store.save_provider_capabilities(&config, &invalid).is_err());
            invalid = record;
            invalid.output_limit = Some(65536);
            assert!(store.save_provider_capabilities(&config, &invalid).is_err());
        }
        drop(store);
        let _ = std::fs::remove_file(path);
    }
}
