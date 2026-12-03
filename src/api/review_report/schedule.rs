//! 周期窗口与调度判据：report_window、due_reports、日期/门禁判定。

use super::*;

pub(crate) fn report_window(
    period_type: &str,
    period: NaiveDate,
) -> Result<(NaiveDate, NaiveDate)> {
    match period_type {
        "day" => Ok((period, period)),
        "week" => Ok((period - Duration::days(6), period)),
        "month" => {
            let start =
                NaiveDate::from_ymd_opt(period.year(), period.month(), 1).context("月窗口起点")?;
            Ok((start, period))
        }
        other => anyhow::bail!("未知 period_type：{other}"),
    }
}

/// 最近一个完整周期（period 锚 = 周期末日）。
/// 今天周一 → 昨天是上周日；其他日子 → 同理取最近一个已过去的周日/上月末。
pub(crate) fn latest_complete_week(today: NaiveDate) -> NaiveDate {
    today - Duration::days((today.weekday().num_days_from_monday() as i64) + 1)
}

pub(crate) fn latest_complete_month(today: NaiveDate) -> NaiveDate {
    // 上个月末 = 本月 1 日的昨天。
    let first = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).expect("本月 1 日");
    first - Duration::days(1)
}

fn gate_is_passed_at(now: DateTime<Local>, day: NaiveDate, hour: u8, minute: u8) -> bool {
    match day
        .and_hms_opt(u32::from(hour), u32::from(minute), 0)
        .map(|naive| Local.from_local_datetime(&naive))
    {
        Some(chrono::LocalResult::Single(gate)) => now >= gate,
        _ => false,
    }
}

fn gate_is_passed(now: DateTime<Local>, day: NaiveDate) -> bool {
    gate_is_passed_at(now, day, 8, 0)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let next = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    }
    .expect("有效次月起点");
    (next - Duration::days(1)).day()
}

fn week_trigger_date(week_end_sunday: NaiveDate, weekday: u8) -> NaiveDate {
    if weekday == 7 {
        week_end_sunday
    } else {
        week_end_sunday + Duration::days(i64::from(weekday))
    }
}

fn month_trigger_date(month_end: NaiveDate, monthly_day: u8) -> NaiveDate {
    let (ny, nm) = if month_end.month() == 12 {
        (month_end.year() + 1, 1)
    } else {
        (month_end.year(), month_end.month() + 1)
    };
    let day = u32::from(monthly_day).min(days_in_month(ny, nm)).max(1);
    NaiveDate::from_ymd_opt(ny, nm, day).expect("有效月回顾触发日")
}

/// 当前时刻已应生成、且仅限「最新完整周期」的待补报告清单。
/// `now` 为本地时刻（生成时刻下限：周期结束次日 08:00 后）。
pub(crate) fn due_reports(now: DateTime<Local>) -> Vec<(&'static str, NaiveDate)> {
    let today = now.date_naive();
    let mut due = Vec::new();
    let week = latest_complete_week(today);
    if gate_is_passed(now, week + Duration::days(1)) {
        due.push(("week", week));
    }
    let month = latest_complete_month(today);
    if gate_is_passed(now, month + Duration::days(1)) {
        due.push(("month", month));
    }
    due
}

/// 按用户配置（各粒度开关 + 触发时机）计算当前应投递到主对话的周期回顾清单。
/// 只取每种粒度**最近一个已过触发时刻的窗口**，绝不追补陈年积压。
pub(crate) fn due_review_cards(
    now: DateTime<Local>,
    settings: &super::settings::ReviewScheduleSettingsDto,
) -> Vec<(&'static str, NaiveDate)> {
    let today = now.date_naive();
    let mut due = Vec::new();

    if settings.daily_enabled {
        let day = if gate_is_passed_at(now, today, settings.daily_hour, settings.daily_minute) {
            today
        } else {
            today - Duration::days(1)
        };
        due.push(("day", day));
    }

    if settings.weekly_enabled {
        let this_sunday =
            today + Duration::days(6 - i64::from(today.weekday().num_days_from_monday()));
        for candidate in [
            this_sunday,
            this_sunday - Duration::days(7),
            this_sunday - Duration::days(14),
        ] {
            let trigger_day = week_trigger_date(candidate, settings.weekly_weekday);
            if gate_is_passed_at(
                now,
                trigger_day,
                settings.weekly_hour,
                settings.weekly_minute,
            ) {
                due.push(("week", candidate));
                break;
            }
        }
    }

    if settings.monthly_enabled {
        let prev_month_end = latest_complete_month(today);
        let prev_first = NaiveDate::from_ymd_opt(prev_month_end.year(), prev_month_end.month(), 1)
            .expect("上月 1 日");
        let prev_prev_month_end = latest_complete_month(prev_first);
        for candidate in [prev_month_end, prev_prev_month_end] {
            let trigger_day = month_trigger_date(candidate, settings.monthly_day);
            if gate_is_passed_at(
                now,
                trigger_day,
                settings.monthly_hour,
                settings.monthly_minute,
            ) {
                due.push(("month", candidate));
                break;
            }
        }
    }

    due
}
