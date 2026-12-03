//! 周期回顾推送开关与触发时机设置（日 / 周 / 月），持久化在 `app_meta`。

use anyhow::{Context, Result};

use crate::config::AppConfig;
use crate::storage::Store;

const REVIEW_SCHEDULE_META_KEY: &str = "review_schedule_settings_v1";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReviewScheduleSettingsDto {
    pub daily_enabled: bool,
    pub daily_hour: u8,
    pub daily_minute: u8,
    pub weekly_enabled: bool,
    /// 1 = 周一 .. 7 = 周日
    pub weekly_weekday: u8,
    pub weekly_hour: u8,
    pub weekly_minute: u8,
    pub monthly_enabled: bool,
    /// 1..=28（或 1..=31，按目标月天数钳制）
    pub monthly_day: u8,
    pub monthly_hour: u8,
    pub monthly_minute: u8,
}

impl Default for ReviewScheduleSettingsDto {
    fn default() -> Self {
        Self {
            daily_enabled: true,
            daily_hour: 21,
            daily_minute: 0,
            weekly_enabled: true,
            weekly_weekday: 1,
            weekly_hour: 8,
            weekly_minute: 0,
            monthly_enabled: true,
            monthly_day: 1,
            monthly_hour: 8,
            monthly_minute: 0,
        }
    }
}

impl ReviewScheduleSettingsDto {
    pub(crate) fn validate(&self) -> Result<()> {
        anyhow::ensure!(self.daily_hour < 24, "日回顾触发小时必须在 0..=23");
        anyhow::ensure!(self.daily_minute < 60, "日回顾触发分钟必须在 0..=59");
        anyhow::ensure!(
            (1..=7).contains(&self.weekly_weekday),
            "周回顾触发星期必须在 1..=7"
        );
        anyhow::ensure!(self.weekly_hour < 24, "周回顾触发小时必须在 0..=23");
        anyhow::ensure!(self.weekly_minute < 60, "周回顾触发分钟必须在 0..=59");
        anyhow::ensure!(
            (1..=31).contains(&self.monthly_day),
            "月回顾触发日期必须在 1..=31"
        );
        anyhow::ensure!(self.monthly_hour < 24, "月回顾触发小时必须在 0..=23");
        anyhow::ensure!(self.monthly_minute < 60, "月回顾触发分钟必须在 0..=59");
        Ok(())
    }
}

pub(crate) fn load_review_schedule_settings(store: &Store) -> Result<ReviewScheduleSettingsDto> {
    let Some(raw) = store.get_meta(REVIEW_SCHEDULE_META_KEY)? else {
        return Ok(ReviewScheduleSettingsDto::default());
    };
    let parsed: ReviewScheduleSettingsDto =
        serde_json::from_str(&raw).context("解析周期回顾调度设置失败")?;
    parsed.validate()?;
    Ok(parsed)
}

pub(crate) fn save_review_schedule_settings(
    store: &Store,
    settings: ReviewScheduleSettingsDto,
) -> Result<ReviewScheduleSettingsDto> {
    settings.validate()?;
    let json = serde_json::to_string(&settings).context("序列化周期回顾调度设置失败")?;
    store.set_meta(REVIEW_SCHEDULE_META_KEY, &json)?;
    Ok(settings)
}

pub fn get_review_schedule_settings() -> Result<ReviewScheduleSettingsDto> {
    let config = AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    load_review_schedule_settings(&store)
}

pub fn set_review_schedule_settings(
    settings: ReviewScheduleSettingsDto,
) -> Result<ReviewScheduleSettingsDto> {
    let config = AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    save_review_schedule_settings(&store, settings)
}
