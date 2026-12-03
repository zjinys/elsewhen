use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

mod metadata;
pub(crate) use metadata::CapabilityRecord;

pub(crate) const UNKNOWN_WINDOW: usize = 32_768;

#[derive(Debug, Clone, Copy)]
pub(crate) struct ContextBudgetSettings {
    pub trigger_percent: Option<i64>,
    pub history_target: Option<i64>,
    pub tool_result_limit: Option<i64>,
}

impl crate::storage::Store {
    pub(crate) fn context_budget_settings(&self) -> Result<ContextBudgetSettings> {
        Ok(self.connection.query_row("SELECT trigger_percent,history_target,tool_result_limit FROM context_budget_settings WHERE singleton=1", [], |row| Ok(ContextBudgetSettings { trigger_percent: row.get(0)?, history_target: row.get(1)?, tool_result_limit: row.get(2)? }))?)
    }

    pub(crate) fn save_context_budget_settings(
        &self,
        settings: ContextBudgetSettings,
    ) -> Result<()> {
        ensure!(
            settings
                .trigger_percent
                .is_none_or(|value| (1..=90).contains(&value)),
            "自动整理比例必须在 1–90 之间"
        );
        ensure!(
            [settings.history_target, settings.tool_result_limit]
                .iter()
                .all(|value| value.is_none_or(|value| value > 0 && value <= u32::MAX as i64)),
            "整理目标与工具上限必须为有效正整数"
        );
        self.connection.execute("UPDATE context_budget_settings SET trigger_percent=?1,history_target=?2,tool_result_limit=?3 WHERE singleton=1", rusqlite::params![settings.trigger_percent,settings.history_target,settings.tool_result_limit])?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub(crate) enum CapacitySource {
    Configured,
    ModelDefault,
    UnknownFallback,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub(crate) struct RequestCapacity {
    pub window: usize,
    pub output_limit: Option<usize>,
    pub source: CapacitySource,
    pub input_limit: Option<usize>,
}

impl RequestCapacity {
    pub(crate) fn annotate(self, report: &mut super::budget::BudgetReport) {
        report.capacity_source = match self.source {
            CapacitySource::Configured => "configured",
            CapacitySource::ModelDefault => "model_default",
            CapacitySource::UnknownFallback => "unknown_fallback",
        };
        report.configured_window =
            (self.source == CapacitySource::Configured).then_some(self.window);
        report.configured_output_limit = self.output_limit;
    }
    pub fn resolve(model: &str, window: Option<i64>, output: Option<i64>) -> Result<Self> {
        let positive = |value: i64| -> Result<usize> {
            ensure!(
                value > 0 && value <= u32::MAX as i64,
                "渠道 token 限额须为有效正整数"
            );
            Ok(value as usize)
        };
        let model = model.trim().rsplit('/').next().unwrap_or_default();
        let (window, source) = match window {
            Some(window) => (positive(window)?, CapacitySource::Configured),
            None => match model.to_ascii_lowercase().as_str() {
                "deepseek-flash"
                | "deepseek-v4.1-flash"
                | "deepseek-v4.1-flash-1017"
                | "deepseek-v4-1-flash-1017"
                | "glm-5.3-flash" => (1_000_000, CapacitySource::ModelDefault),
                "gemini-4-hydrogen" | "gemini-4-hydrogen-xhigh" => {
                    (1_048_576, CapacitySource::ModelDefault)
                }
                "gpt-6.1-sol" => (1_050_000, CapacitySource::ModelDefault),
                _ => (UNKNOWN_WINDOW, CapacitySource::UnknownFallback),
            },
        };
        let resolved = Self {
            input_limit: None,
            window,
            output_limit: output.map(positive).transpose()?,
            source,
        };
        if let Some(output) = resolved.output_limit {
            super::budget::input_limit(resolved.window, output)?;
        }
        Ok(resolved)
    }

    pub fn output(self, target: usize) -> usize {
        self.output_limit
            .map_or_else(
                || target.min((self.window / 4).max(1)),
                |limit| limit.min(target),
            )
            .max(1)
    }

    pub(crate) fn input(self, window: usize, output: usize) -> Result<usize> {
        let limit = super::budget::input_limit(window, output)?;
        Ok(self.input_limit.map_or(limit, |cap| cap.min(limit)))
    }

    pub fn for_config(config: &crate::storage::AiProviderConfig) -> Result<Self> {
        Self::resolve(&config.model, config.context_window, config.max_tokens)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_capacity_and_output_survive_task_targets() {
        let capacity = RequestCapacity::resolve("unknown", Some(131_072), Some(1024)).unwrap();
        assert_eq!(capacity.window, 131_072);
        assert_eq!(capacity.source, CapacitySource::Configured);
        assert_eq!(capacity.output(16_384), 1024);
        assert_eq!(capacity.output(512), 512);
        assert_eq!(
            RequestCapacity::resolve("unknown", Some(4096), None)
                .unwrap()
                .output(32768),
            1024
        );
        assert_eq!(
            RequestCapacity::resolve("unknown", Some(131072), None)
                .unwrap()
                .output(32768),
            32768
        );
        assert_eq!(
            RequestCapacity::resolve("unknown", None, None)
                .unwrap()
                .source,
            CapacitySource::UnknownFallback
        );
    }

    #[test]
    fn known_model_windows_apply_unless_configured() {
        for (model, expected) in [
            ("deepseek-flash", 1_000_000),
            ("deepseek-v4.1-flash", 1_000_000),
            ("deepseek/deepseek-v4.1-flash-1017", 1_000_000),
            ("deepseek-v4-1-flash-1017", 1_000_000),
            ("glm-5.3-flash", 1_000_000),
            ("gemini-4-hydrogen", 1_048_576),
            ("gemini-4-hydrogen-xhigh", 1_048_576),
            ("gpt-6.1-sol", 1_050_000),
        ] {
            let capacity = RequestCapacity::resolve(model, None, Some(40_000)).unwrap();
            assert_eq!(capacity.window, expected, "{model}");
            assert_eq!(capacity.source, CapacitySource::ModelDefault);
            assert_eq!(
                RequestCapacity::resolve(model, Some(65_536), None)
                    .unwrap()
                    .window,
                65_536
            );
        }
        assert_eq!(
            RequestCapacity::resolve("unknown", None, None)
                .unwrap()
                .window,
            32_768
        );
    }

    #[test]
    fn invalid_and_conflicting_capacity_is_rejected() {
        for invalid in [0, -1, u32::MAX as i64 + 1] {
            assert!(RequestCapacity::resolve("unknown", Some(invalid), None).is_err());
            assert!(RequestCapacity::resolve("unknown", None, Some(invalid)).is_err());
        }
        assert!(RequestCapacity::resolve("unknown", Some(4096), Some(4096)).is_err());
    }

    #[test]
    fn saved_capacity_survives_reopen_and_duplicate_and_can_reset() {
        let path =
            std::env::temp_dir().join(format!("elsewhen-capacity-{}.db", uuid::Uuid::new_v4()));
        let store = crate::storage::Store::open(&path).unwrap();
        let id = store
            .save_ai_provider_config(
                None,
                "capacity",
                "openai-compatible",
                "http://127.0.0.1:1",
                "unknown",
                "key",
                0.7,
                None,
            )
            .unwrap();
        store
            .save_provider_capacity(&id, Some(131_072), Some(1024))
            .unwrap();
        let duplicate = store.duplicate_ai_provider_config(&id).unwrap();
        drop(store);
        let store = crate::storage::Store::open(&path).unwrap();
        for provider in store.list_ai_provider_configs().unwrap() {
            assert_eq!(provider.context_window, Some(131_072));
            assert_eq!(provider.max_tokens, Some(1024));
        }
        assert!(store.save_provider_capacity(&id, Some(0), None).is_err());
        store
            .save_provider_capacity(&duplicate, None, None)
            .unwrap();
        let reset = store
            .list_ai_provider_configs()
            .unwrap()
            .into_iter()
            .find(|provider| provider.id == duplicate)
            .unwrap();
        assert_eq!(reset.context_window, None);
        assert_eq!(reset.max_tokens, None);
        drop(store);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn organization_preferences_are_independent_and_validated() {
        let path = std::env::temp_dir().join(format!(
            "elsewhen-budget-settings-{}.db",
            uuid::Uuid::new_v4()
        ));
        let store = crate::storage::Store::open(&path).unwrap();
        let settings = store.context_budget_settings().unwrap();
        assert!(settings.trigger_percent.is_none());
        assert!(
            store
                .save_context_budget_settings(ContextBudgetSettings {
                    trigger_percent: Some(91),
                    ..settings
                })
                .is_err()
        );
        assert!(
            store
                .save_context_budget_settings(ContextBudgetSettings {
                    history_target: Some(0),
                    ..settings
                })
                .is_err()
        );
        store
            .save_context_budget_settings(ContextBudgetSettings {
                trigger_percent: Some(70),
                history_target: Some(4096),
                tool_result_limit: Some(1024),
            })
            .unwrap();
        drop(store);
        let store = crate::storage::Store::open(&path).unwrap();
        assert_eq!(
            store.context_budget_settings().unwrap().history_target,
            Some(4096)
        );
        store.save_context_budget_settings(settings).unwrap();
        assert!(
            store
                .context_budget_settings()
                .unwrap()
                .history_target
                .is_none()
        );
        drop(store);
        std::fs::remove_file(path).unwrap();
    }
}
