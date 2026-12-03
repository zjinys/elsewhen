use super::chat_card::{
    CardTickOutcome, PERIOD_REVIEW_KIND, PERIOD_REVIEW_PREFIX, PeriodReviewCardPayload,
    build_period_review_input, build_period_review_prompt, deliver_due_review_card,
    validate_and_assemble_payload,
};
use super::settings::{
    ReviewScheduleSettingsDto, load_review_schedule_settings, save_review_schedule_settings,
};
use super::*;

#[test]
fn review_schedule_settings_defaults_persist_and_validate() {
    let (_g, store) = open_pinned_store();
    let defaults = load_review_schedule_settings(&store).unwrap();
    assert_eq!(defaults, ReviewScheduleSettingsDto::default());
    assert!(defaults.daily_enabled);
    assert_eq!((defaults.daily_hour, defaults.daily_minute), (21, 0));
    assert_eq!(
        (
            defaults.weekly_enabled,
            defaults.weekly_weekday,
            defaults.weekly_hour
        ),
        (true, 1, 8)
    );
    assert_eq!(
        (
            defaults.monthly_enabled,
            defaults.monthly_day,
            defaults.monthly_hour
        ),
        (true, 1, 8)
    );

    let custom = ReviewScheduleSettingsDto {
        daily_enabled: false,
        daily_hour: 22,
        daily_minute: 30,
        weekly_enabled: true,
        weekly_weekday: 7,
        weekly_hour: 20,
        weekly_minute: 15,
        monthly_enabled: true,
        monthly_day: 28,
        monthly_hour: 9,
        monthly_minute: 45,
    };
    save_review_schedule_settings(&store, custom.clone()).unwrap();
    assert_eq!(load_review_schedule_settings(&store).unwrap(), custom);

    for bad in [
        ReviewScheduleSettingsDto {
            daily_hour: 24,
            ..custom.clone()
        },
        ReviewScheduleSettingsDto {
            weekly_weekday: 0,
            ..custom.clone()
        },
        ReviewScheduleSettingsDto {
            weekly_weekday: 8,
            ..custom.clone()
        },
        ReviewScheduleSettingsDto {
            monthly_day: 0,
            ..custom.clone()
        },
        ReviewScheduleSettingsDto {
            monthly_day: 32,
            ..custom.clone()
        },
        ReviewScheduleSettingsDto {
            monthly_minute: 60,
            ..custom.clone()
        },
    ] {
        assert!(save_review_schedule_settings(&store, bad).is_err());
    }
}

#[test]
fn due_review_cards_respects_switches_and_custom_times() {
    let settings = ReviewScheduleSettingsDto {
        daily_enabled: true,
        daily_hour: 21,
        daily_minute: 0,
        weekly_enabled: true,
        weekly_weekday: 7,
        weekly_hour: 20,
        weekly_minute: 0,
        monthly_enabled: true,
        monthly_day: 31,
        monthly_hour: 9,
        monthly_minute: 0,
    };

    // 2026-03-01 20:59（周日 20:59）：
    // - 日回顾未到 21:00 -> 昨日 2026-02-28
    // - 周回顾配周日 20:00 -> 本周日 2026-03-01 已过 20:00
    // - 月回顾 2026-01 月末对应次月(2月)第31天钳制为 2026-02-28 09:00 -> 已过
    let due = due_review_cards(local_at(2026, 3, 1, 20, 59), &settings);
    assert_eq!(
        due,
        vec![
            ("day", NaiveDate::from_ymd_opt(2026, 2, 28).unwrap()),
            ("week", NaiveDate::from_ymd_opt(2026, 3, 1).unwrap()),
            ("month", NaiveDate::from_ymd_opt(2026, 1, 31).unwrap()),
        ]
    );

    // 2026-03-01 21:00 -> 日回顾切为今天 2026-03-01。
    let due_night = due_review_cards(local_at(2026, 3, 1, 21, 0), &settings);
    assert!(
        due_night
            .iter()
            .any(|(t, d)| *t == "day" && *d == NaiveDate::from_ymd_opt(2026, 3, 1).unwrap())
    );

    // 全关 -> 空。
    let disabled = ReviewScheduleSettingsDto {
        daily_enabled: false,
        weekly_enabled: false,
        monthly_enabled: false,
        ..settings
    };
    assert!(due_review_cards(local_at(2026, 3, 1, 21, 0), &disabled).is_empty());
}

#[test]
fn delivers_goal_aligned_review_card_to_main_chat_idempotently() {
    let (_g, store) = open_pinned_store();
    let conversation_id = store.create_conversation(Some("主对话流"), None).unwrap();

    // 空窗跳过，不建卡片也不打 AI。
    let now = local_at(2026, 11, 28, 21, 10);
    let settings = ReviewScheduleSettingsDto {
        weekly_enabled: false,
        monthly_enabled: false,
        ..Default::default()
    };
    let ai_reply = serde_json::json!({
        "headline": "完成核心接口梳理，目标推进稳健",
        "execution_summary": "今天记录了 1 条核心研发事件，并完成 1 项目标相关待办。",
        "goal_alignments": [{
            "goal_content": "上线个人知识系统",
            "status": "on_track",
            "assessment": "已完成桥接与调度设计，紧贴当前聚焦的「主对话投递」。",
            "next_step": "明天补充 Flutter 端设置卡片联调"
        }],
        "off_goal_note": ""
    })
    .to_string();
    let provider = ScriptedProvider(vec![Ok(ai_reply)]);

    let empty_outcome = deliver_due_review_card(&store, now, &settings, Some(&provider)).unwrap();
    assert!(matches!(empty_outcome, CardTickOutcome::Idle));

    // 种入活跃目标、当天的可记录事件和已完成待办。
    let goal_id = Uuid::new_v4().to_string();
    let ts = Utc::now().to_rfc3339();
    store
        .connection
        .execute(
            "INSERT INTO goals (id, content, phase, status, why, current_focus, blocker, done_criteria, created_at, updated_at)
             VALUES (?1, '上线个人知识系统', 'near', 'active', '沉淀长期笔记', '主对话投递', '同步验证', '完成端到端上线', ?2, ?2)",
            rusqlite::params![goal_id, ts],
        )
        .unwrap();
    let day = NaiveDate::from_ymd_opt(2026, 11, 28).unwrap();
    seed_event(
        &store,
        "设计主对话周期回顾卡片并打通目标对照",
        noon(day),
        &analysis_json(&["开发"], true),
    );
    let todo = store
        .create_todo(
            "补齐周/月设置项持久化",
            "normal",
            None,
            None,
            None,
            None,
            false,
        )
        .unwrap();
    store
        .connection
        .execute(
            "UPDATE todos SET status='done', updated_at=?1 WHERE id=?2",
            rusqlite::params![noon(day).to_rfc3339(), todo.id],
        )
        .unwrap();

    // Prompt 必须带上活跃目标维度（why/current_focus/blocker/done_criteria）和事件摘要。
    let input = build_period_review_input(&store, "day", day)
        .unwrap()
        .unwrap();
    let prompt = build_period_review_prompt(&input, false);
    assert!(prompt.contains("上线个人知识系统"));
    assert!(prompt.contains("current_focus: 主对话投递"));
    assert!(prompt.contains("done_criteria: 完成端到端上线"));
    assert!(prompt.contains("补齐周/月设置项持久化"));

    // 第一次投递成功。
    let first = deliver_due_review_card(&store, now, &settings, Some(&provider)).unwrap();
    let message_id = match first {
        CardTickOutcome::Delivered {
            period_type,
            period,
            message_id,
        } => {
            assert_eq!(period_type, "day");
            assert_eq!(period, "2026-11-28");
            message_id
        }
        other => panic!("预期 Delivered，实际：{other:?}"),
    };

    let messages = store.list_messages(&conversation_id).unwrap();
    let card = messages.iter().find(|m| m.id == message_id).unwrap();
    assert_eq!(card.kind, PERIOD_REVIEW_KIND);
    assert_eq!(card.message_ref.as_deref(), Some("review:day:2026-11-28"));
    let json_raw = card.content.strip_prefix(PERIOD_REVIEW_PREFIX).unwrap();
    let payload: PeriodReviewCardPayload = serde_json::from_str(json_raw).unwrap();
    assert_eq!(payload.event_count, 1);
    assert_eq!(payload.todo_done_count, 1);
    assert_eq!(payload.goal_alignments.len(), 1);
    assert_eq!(payload.goal_alignments[0].goal_id, goal_id);
    assert_eq!(payload.goal_alignments[0].status, "on_track");
    assert!(payload.provenance.contains("本地账本"));

    // 同一天再次运行必须幂等跳过。
    let second = deliver_due_review_card(&store, now, &settings, Some(&provider)).unwrap();
    assert!(matches!(second, CardTickOutcome::Idle));
}

#[test]
fn review_card_validation_rejects_unmatched_goal_and_invalid_status() {
    let (_g, store) = open_pinned_store();
    let _goal = seed_goal(&store, "每周运动三次");
    let day = NaiveDate::from_ymd_opt(2026, 11, 28).unwrap();
    seed_event(
        &store,
        "去健身房",
        noon(day),
        &analysis_json(&["运动"], true),
    );
    let input = build_period_review_input(&store, "day", day)
        .unwrap()
        .unwrap();

    // 幻觉目标文本被拒绝。
    let bad_goal = r#"{"headline":"h","execution_summary":"s","goal_alignments":[{"goal_content":"虚构目标","status":"on_track","assessment":"a"}]}"#;
    assert!(validate_and_assemble_payload(bad_goal, &input, Utc::now(), false).is_err());

    // 非法 status 被拒绝。
    let bad_status = r#"{"headline":"h","execution_summary":"s","goal_alignments":[{"goal_content":"每周运动三次","status":"unknown","assessment":"a"}]}"#;
    assert!(validate_and_assemble_payload(bad_status, &input, Utc::now(), false).is_err());
}
