//! 主动周期回顾卡片：按日/周/月粒度生成目标对齐回顾，直接投递到主对话流。

use rusqlite::OptionalExtension;

use super::build::{ReportStats, fmt_date};
use super::detect::{finish_run, start_run};
use super::*;
use crate::api::{EventAnalysisV1, entry_is_recordable};
use crate::storage::TodoStatus;

pub(crate) const PERIOD_REVIEW_KIND: &str = "period_review";
pub(crate) const PERIOD_REVIEW_PREFIX: &str = "period-review-v1\n";

const MAX_SAMPLE_EVENTS: usize = 40;
const MAX_SAMPLE_TODOS: usize = 15;
const GOAL_ALIGNMENT_STATUSES: [&str; 5] = [
    "on_track",
    "slow",
    "off_track",
    "stalled",
    "no_direct_evidence",
];

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct FullGoalSnapshot {
    pub id: String,
    pub phase: String,
    pub content: String,
    pub why: String,
    pub current_focus: String,
    pub blocker: String,
    pub done_criteria: String,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct PeriodReviewInput {
    pub period_type: String,
    pub period: String,
    pub start_date: String,
    pub end_date: String,
    pub stats: ReportStats,
    pub goals: Vec<FullGoalSnapshot>,
    pub event_excerpts: Vec<String>,
    pub completed_todos: Vec<String>,
    pub open_todos: Vec<String>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct GoalAlignmentItem {
    pub goal_id: String,
    pub goal_phase: String,
    pub goal_content: String,
    pub status: String,
    pub assessment: String,
    #[serde(default)]
    pub next_step: String,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct NamedStat {
    pub label: String,
    pub count: i64,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct PeriodReviewCardPayload {
    pub schema_version: String,
    pub period_type: String,
    pub period: String,
    pub start_date: String,
    pub end_date: String,
    pub generated_at: String,
    pub event_count: i64,
    pub todo_done_count: i64,
    pub sample_event_count: usize,
    pub by_event_type: Vec<NamedStat>,
    pub by_project: Vec<NamedStat>,
    pub headline: String,
    pub execution_summary: String,
    pub goal_alignments: Vec<GoalAlignmentItem>,
    pub off_goal_note: String,
    pub provenance: String,
}

#[derive(Clone, Debug)]
pub(crate) enum CardTickOutcome {
    Idle,
    NoProvider,
    Delivered {
        period_type: String,
        period: String,
        message_id: String,
    },
    Failed {
        ref_key: String,
        error: String,
    },
}

pub(crate) fn main_conversation_id(store: &Store) -> Result<Option<String>> {
    store
        .connection
        .query_row(
            "SELECT id FROM conversations
             WHERE archived=0 AND wiki_page_slug IS NULL
               AND assistant_mode NOT IN ('knowledge_mentor','goal_mentor')
             ORDER BY CASE WHEN title='主对话流' THEN 0 ELSE 1 END, created_at, id
             LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(Into::into)
}

fn active_full_goal_snapshots(store: &Store) -> Result<Vec<FullGoalSnapshot>> {
    let mut statement = store.connection.prepare(
        "SELECT id, phase, content,
                COALESCE(why, ''),
                COALESCE(current_focus, ''),
                COALESCE(blocker, ''),
                COALESCE(done_criteria, '')
         FROM goals WHERE status='active'
         ORDER BY created_at ASC, id ASC",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(FullGoalSnapshot {
            id: row.get(0)?,
            phase: row.get(1)?,
            content: row.get(2)?,
            why: row.get(3)?,
            current_focus: row.get(4)?,
            blocker: row.get(5)?,
            done_criteria: row.get(6)?,
        })
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let single_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single_line.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}

fn local_day_str(rfc3339: &str) -> Option<NaiveDate> {
    DateTime::parse_from_rfc3339(rfc3339)
        .ok()
        .map(|dt| dt.with_timezone(&Local).date_naive())
}

fn local_stamp_str(rfc3339: &str) -> String {
    DateTime::parse_from_rfc3339(rfc3339)
        .map(|dt| dt.with_timezone(&Local).format("%m-%d %H:%M").to_string())
        .unwrap_or_else(|_| rfc3339.chars().take(16).collect())
}

pub(crate) fn build_period_review_input(
    store: &Store,
    period_type: &str,
    period: NaiveDate,
) -> Result<Option<PeriodReviewInput>> {
    let (start, end) = report_window(period_type, period)?;
    let stats = super::build::collect_report_stats(store, start, end)?;
    if stats.total == 0 && stats.todo_done_count == 0 {
        return Ok(None);
    }

    let mut event_excerpts = Vec::new();
    for event in store.events_between(start, end)? {
        if !entry_is_recordable(store, &event.id) {
            continue;
        }
        if event_excerpts.len() >= MAX_SAMPLE_EVENTS {
            break;
        }
        let analysis = store
            .event_analysis_detail(&event.id)?
            .and_then(|detail| detail.result_json)
            .and_then(|raw| EventAnalysisV1::parse(&raw).ok());
        let stamp = local_stamp_str(&event.recorded_at);
        let line = if let Some(a) = analysis {
            let body = if a.summary.trim().is_empty() {
                truncate_chars(&event.raw_text, 100)
            } else {
                truncate_chars(&a.summary, 100)
            };
            let projects = if a.projects.is_empty() {
                String::new()
            } else {
                format!(" #{}", a.projects.join(" #"))
            };
            format!("[{stamp}] [{}] {body}{projects}", a.event_type.trim())
        } else {
            format!("[{stamp}] {}", truncate_chars(&event.raw_text, 100))
        };
        event_excerpts.push(line);
    }

    let mut completed_todos = Vec::new();
    let mut open_todos = Vec::new();
    for todo in store.list_todos(None)? {
        match todo.status {
            TodoStatus::Done => {
                if local_day_str(&todo.updated_at).is_some_and(|d| d >= start && d <= end)
                    && completed_todos.len() < MAX_SAMPLE_TODOS
                {
                    completed_todos.push(truncate_chars(&todo.title, 80));
                }
            }
            TodoStatus::Open => {
                if open_todos.len() < MAX_SAMPLE_TODOS {
                    let due = todo
                        .due_at
                        .as_deref()
                        .and_then(local_day_str)
                        .map(|d| format!(" (截止 {})", fmt_date(d)))
                        .unwrap_or_default();
                    open_todos.push(format!("{}{due}", truncate_chars(&todo.title, 80)));
                }
            }
            TodoStatus::Archived => {}
        }
    }

    let goals = active_full_goal_snapshots(store)?;
    Ok(Some(PeriodReviewInput {
        period_type: period_type.to_string(),
        period: fmt_date(period),
        start_date: fmt_date(start),
        end_date: fmt_date(end),
        stats,
        goals,
        event_excerpts,
        completed_todos,
        open_todos,
    }))
}

pub(crate) fn build_period_review_prompt(input: &PeriodReviewInput, locale_is_en: bool) -> String {
    let period_word_zh = match input.period_type.as_str() {
        "day" => "今天",
        "week" => "这周",
        "month" => "这个月",
        _ => "这段时间",
    };
    let period_word_en = match input.period_type.as_str() {
        "day" => "today",
        "week" => "this week",
        "month" => "this month",
        _ => "this period",
    };
    let mut prompt = String::new();
    if locale_is_en {
        prompt.push_str(&format!(
            "You are a calm, direct personal thinking partner writing {period_word_en}'s review directly to \"you\".\n\
             Output STRICT JSON ONLY (no markdown code fence), matching:\n\
             {{\"headline\":\"...\",\"execution_summary\":\"...\",\"goal_alignments\":[{{\"goal_content\":\"...\",\"status\":\"on_track|slow|off_track|stalled|no_direct_evidence\",\"assessment\":\"...\",\"next_step\":\"...\"}}],\"off_goal_note\":\"...\"}}\n\
             Style & truthfulness rules:\n\
             1. Sound like a real person talking casually and clearly — no corporate jargon (avoid phrases like \"within the period\", \"recordable events\", \"behavioral maintenance\", \"gap remains\", or \"execution records\"). Say \"{period_word_en}\".\n\
             2. Don't repeat raw header counts in prose (\"N events · M completed todos\" is already shown above), and don't repeat the same event across headline, execution_summary, and off_goal_note.\n\
             3. Keep it crisp: on a quiet day with 1–2 logs, 1–2 short sentences are plenty; never pad with filler.\n\
             4. Facts only: stick strictly to the logged events, todos, and active goals below. Never invent counts or events.\n\
             5. `goal_content` MUST match an active goal verbatim. If there are NO active goals, `goal_alignments` MUST be [].\n\
             6. Leave `off_goal_note` as \"\" unless significant off-goal effort clearly happened and wasn't already covered.\n\
             7. Keep headline <= 55 chars, execution_summary <= 220 chars, assessment <= 160 chars, next_step <= 90 chars, off_goal_note <= 140 chars.\n",
        ));
    } else {
        prompt.push_str(&format!(
            "你是懂事、说话实在的个人复盘搭档，正在用自然的口吻直接跟「你」聊{period_word_zh}的进展。\n\
             只输出合法 JSON（禁止 Markdown 代码块围栏），格式：\n\
             {{\"headline\":\"一句话点出核心情况（≤28字）\",\"execution_summary\":\"用自然人话简述{period_word_zh}实际做了什么、有哪些未完待办值得顺手提一句（40-120字）\",\"goal_alignments\":[{{\"goal_content\":\"逐字来自活跃目标快照\",\"status\":\"on_track|slow|off_track|stalled|no_direct_evidence\",\"assessment\":\"对照这个目标目前的聚焦和卡点，实话实说动没动、卡在哪（≤90字）\",\"next_step\":\"顺手可执行的一小步建议（可为空字符串）\"}}],\"off_goal_note\":\"只有在明显花了大块精力在目标之外、且正文还没展开时才写；否则直接留空字符串 \\\"\\\"\" }}\n\
             表达与事实红线：\n\
             1. 像人说话，禁止 AI 公文/汇报腔：禁用「周期内」「本日」「共产生X项可记录事件」「属于……维度」「行为保持」「习惯维护」「执行记录」「暂无推进记录」「完成标准仍有差距」等生硬词汇，直接说「{period_word_zh}」和「你」。\n\
             2. 卡片顶部已经展示了记录条数和完成待办数，正文不要复读统计数字；同一件事（比如散步）只提一次，不要在 headline、正文、off_goal_note 里来回重复。\n\
             3. 事实有多少写多少，不凑字数：如果{period_word_zh}只记了一两件小事，用一两句实在话说明白即可。\n\
             4. 严格基于下文真实记录与目标快照，绝不编造数字或没发生过的事；`goal_content` 必须逐字匹配下方目标；若无活跃目标，`goal_alignments` 必须为 []。\n\
             5. status 只能取 on_track / slow / off_track / stalled / no_direct_evidence。\n",
        ));
    }

    prompt.push_str(&format!(
        "\nWindow: {} ({} ~ {})\nStats: total_recordable_events={}, completed_todos={}\n",
        input.period_type,
        input.start_date,
        input.end_date,
        input.stats.total,
        input.stats.todo_done_count
    ));
    for (label, groups) in [
        ("ByEventType", &input.stats.by_event_type),
        ("ByPerson", &input.stats.by_person),
        ("ByProject", &input.stats.by_project),
        ("ByActivity", &input.stats.by_activity),
    ] {
        if !groups.is_empty() {
            let s = groups
                .iter()
                .map(|(k, v)| format!("{k}×{v}"))
                .collect::<Vec<_>>()
                .join(", ");
            prompt.push_str(&format!("- {label}: {s}\n"));
        }
    }

    prompt.push_str("\nActive Goals Snapshot:\n");
    if input.goals.is_empty() {
        prompt.push_str("(None)\n");
    } else {
        for (idx, g) in input.goals.iter().enumerate() {
            prompt.push_str(&format!(
                "{}. [{}] {}\n   why: {}\n   current_focus: {}\n   blocker: {}\n   done_criteria: {}\n",
                idx + 1,
                g.phase,
                g.content,
                g.why,
                g.current_focus,
                g.blocker,
                g.done_criteria
            ));
        }
    }

    prompt.push_str(&format!(
        "\nSampled Recordable Events ({} of {}):\n",
        input.event_excerpts.len(),
        input.stats.total
    ));
    if input.event_excerpts.is_empty() {
        prompt.push_str("(None)\n");
    } else {
        for item in &input.event_excerpts {
            prompt.push_str(&format!("- {item}\n"));
        }
    }

    prompt.push_str("\nCompleted Todos In Window:\n");
    if input.completed_todos.is_empty() {
        prompt.push_str("(None)\n");
    } else {
        for title in &input.completed_todos {
            prompt.push_str(&format!("- {title}\n"));
        }
    }

    prompt.push_str("\nOpen Todos Snapshot:\n");
    if input.open_todos.is_empty() {
        prompt.push_str("(None)\n");
    } else {
        for title in &input.open_todos {
            prompt.push_str(&format!("- {title}\n"));
        }
    }

    prompt
}

#[derive(serde::Deserialize)]
struct RawAiPeriodReview {
    headline: String,
    execution_summary: String,
    #[serde(default)]
    goal_alignments: Vec<RawAiGoalAlignment>,
    #[serde(default)]
    off_goal_note: String,
}

#[derive(serde::Deserialize)]
struct RawAiGoalAlignment {
    goal_content: String,
    status: String,
    assessment: String,
    #[serde(default)]
    next_step: String,
}

fn provenance_text(input: &PeriodReviewInput, locale_is_en: bool) -> String {
    let goals_n = input.goals.len();
    let sample_n = input.event_excerpts.len();
    let total_n = input.stats.total;
    if locale_is_en {
        format!(
            "Generated by AI against {goals_n} active goal(s) · read {sample_n}/{total_n} local records alongside ledger counts ({total_n} events, {} completed todos by latest update).",
            input.stats.todo_done_count
        )
    } else {
        format!(
            "由 AI 对照 {goals_n} 项活跃目标整理 · 已读 {sample_n}/{total_n} 条本地记录，统计来自本地账本（待办完成日按最近更新时间计）",
        )
    }
}

pub(crate) fn validate_and_assemble_payload(
    raw: &str,
    input: &PeriodReviewInput,
    now_utc: DateTime<Utc>,
    locale_is_en: bool,
) -> Result<PeriodReviewCardPayload> {
    let stripped = super::build::strip_code_fence(raw);
    let parsed: RawAiPeriodReview =
        serde_json::from_str(stripped).context("周期回顾 AI 输出不是合法 JSON 对象")?;

    let headline = parsed.headline.trim().to_string();
    let execution_summary = parsed.execution_summary.trim().to_string();
    anyhow::ensure!(!headline.is_empty(), "headline 不能为空");
    anyhow::ensure!(!execution_summary.is_empty(), "execution_summary 不能为空");

    let mut alignments = Vec::new();
    let mut seen_goal_ids = std::collections::HashSet::new();
    for (idx, item) in parsed.goal_alignments.into_iter().enumerate() {
        let goal_content = item.goal_content.trim();
        let Some(matched_goal) = input
            .goals
            .iter()
            .find(|g| g.content.trim() == goal_content)
        else {
            anyhow::bail!("第 {idx} 项 goal_content 未逐字命中活跃目标：{goal_content}");
        };
        let status = item.status.trim().to_string();
        anyhow::ensure!(
            GOAL_ALIGNMENT_STATUSES.contains(&status.as_str()),
            "第 {idx} 项 status 不合法：{status}"
        );
        let assessment = item.assessment.trim().to_string();
        anyhow::ensure!(!assessment.is_empty(), "第 {idx} 项 assessment 不能为空");
        if !seen_goal_ids.insert(matched_goal.id.clone()) {
            continue;
        }
        alignments.push(GoalAlignmentItem {
            goal_id: matched_goal.id.clone(),
            goal_phase: matched_goal.phase.clone(),
            goal_content: matched_goal.content.clone(),
            status,
            assessment,
            next_step: item.next_step.trim().to_string(),
        });
    }

    Ok(PeriodReviewCardPayload {
        schema_version: "period-review-v1".to_string(),
        period_type: input.period_type.clone(),
        period: input.period.clone(),
        start_date: input.start_date.clone(),
        end_date: input.end_date.clone(),
        generated_at: now_utc.to_rfc3339(),
        event_count: input.stats.total,
        todo_done_count: input.stats.todo_done_count,
        sample_event_count: input.event_excerpts.len(),
        by_event_type: input
            .stats
            .by_event_type
            .iter()
            .take(5)
            .map(|(label, count)| NamedStat {
                label: label.clone(),
                count: *count,
            })
            .collect(),
        by_project: input
            .stats
            .by_project
            .iter()
            .take(5)
            .map(|(label, count)| NamedStat {
                label: label.clone(),
                count: *count,
            })
            .collect(),
        headline,
        execution_summary,
        goal_alignments: alignments,
        off_goal_note: parsed.off_goal_note.trim().to_string(),
        provenance: provenance_text(input, locale_is_en),
    })
}

fn review_card_exists(store: &Store, ref_key: &str) -> Result<bool> {
    store
        .connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE kind=?1 AND ref=?2)",
            rusqlite::params![PERIOD_REVIEW_KIND, ref_key],
            |row| row.get(0),
        )
        .map_err(Into::into)
}

pub(crate) fn deliver_due_review_card(
    store: &Store,
    now_local: DateTime<Local>,
    settings: &super::settings::ReviewScheduleSettingsDto,
    provider: Option<&dyn crate::ai::provider::AiProvider>,
) -> Result<CardTickOutcome> {
    let Some(conversation_id) = main_conversation_id(store)? else {
        return Ok(CardTickOutcome::Idle);
    };
    let locale_is_en = store
        .get_meta("ui_locale")?
        .as_deref()
        .is_some_and(|s| s.starts_with("en"));

    for (period_type, period) in due_review_cards(now_local, settings) {
        let ref_key = format!("review:{period_type}:{}", fmt_date(period));
        if review_card_exists(store, &ref_key)? {
            continue;
        }
        let Some(input) = build_period_review_input(store, period_type, period)? else {
            continue;
        };
        let Some(ai) = provider else {
            return Ok(CardTickOutcome::NoProvider);
        };
        let run_id = start_run(store, "period-review-card", &ref_key)?;
        let prompt = build_period_review_prompt(&input, locale_is_en);
        let outcome = (|| -> Result<String> {
            let reply = ai.generate_reply_with_tools(
                vec![crate::ai::memory::ContextMessage::new("user", prompt)],
                None,
            )?;
            if !reply.tool_calls.is_empty() {
                anyhow::bail!("周期回顾生成不应触发工具调用");
            }
            let payload =
                validate_and_assemble_payload(&reply.content, &input, Utc::now(), locale_is_en)?;
            let body = format!(
                "{PERIOD_REVIEW_PREFIX}{}",
                serde_json::to_string(&payload).context("序列化周期回顾卡片")?
            );
            let transaction = store.begin_write_transaction()?;
            if review_card_exists(store, &ref_key)? {
                return Ok(String::new());
            }
            let message_id = store.insert_message_with_kind(
                &conversation_id,
                "assistant",
                &body,
                None,
                None,
                PERIOD_REVIEW_KIND,
                Some(&ref_key),
            )?;
            if let Some(transaction) = transaction {
                transaction.commit()?;
            }
            Ok(message_id)
        })();
        match outcome {
            Ok(message_id) => {
                finish_run(store, &run_id, "succeeded", None, Some(1))?;
                if message_id.is_empty() {
                    continue;
                }
                return Ok(CardTickOutcome::Delivered {
                    period_type: period_type.to_string(),
                    period: fmt_date(period),
                    message_id,
                });
            }
            Err(error) => {
                let message = format!("{error:#}");
                finish_run(store, &run_id, "failed", Some(&message), None)?;
                return Ok(CardTickOutcome::Failed {
                    ref_key,
                    error: message,
                });
            }
        }
    }

    Ok(CardTickOutcome::Idle)
}
