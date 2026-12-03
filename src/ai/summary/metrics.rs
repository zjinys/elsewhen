use super::*;
use crate::ai::budget::BudgetReport;

pub(super) fn record(
    store: &Store,
    conversation: &str,
    reason: &str,
    before: &BudgetReport,
    after: &BudgetReport,
    elapsed: std::time::Duration,
) -> Result<()> {
    let key = content_hash(
        &json!([
            "projection_metrics",
            conversation,
            reason,
            before.payload_hash,
            after.payload_hash
        ])
        .to_string(),
    );
    let previous: Option<String> = store.connection.query_row(
        "SELECT metrics_json FROM chat_compaction_attempts WHERE conversation_id=?1 AND metrics_json IS NOT NULL ORDER BY updated_at DESC,rowid DESC LIMIT 1",
        [conversation], |row| row.get(0),
    ).optional()?;
    let previous = previous.and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
    let completed_turns: i64 = store.connection.query_row(
        "SELECT COUNT(*) FROM messages WHERE conversation_id=?1 AND role='assistant'",
        [conversation],
        |row| row.get(0),
    )?;
    let requests: i64 = store.connection.query_row(
        "SELECT COALESCE(SUM(request_count),0) FROM chat_runs WHERE conversation_id=?1",
        [conversation],
        |row| row.get(0),
    )?;
    let comparable = previous.as_ref().is_some_and(|previous| {
        previous["model"] == before.model
            && previous["window"] == before.window
            && previous["output_reserve"] == before.output_reserve
            && previous["tools_tokens"] == before.tools_tokens
    });
    let metrics = json!({
        "reason":reason,"model":before.model,"window":before.window,"output_reserve":before.output_reserve,"tools_tokens":before.tools_tokens,
        "before":before.input_tokens_before,"after":after.input_tokens_before,
        "released_tokens":before.input_tokens_before.saturating_sub(after.input_tokens_before),
        "elapsed_ms":elapsed.as_millis(),"completed_turns":completed_turns,"requests":requests,
        "turns_since_previous":previous.as_ref().and_then(|value| value["completed_turns"].as_i64()).map(|count| completed_turns.saturating_sub(count)),
        "requests_since_previous":previous.as_ref().and_then(|value| value["requests"].as_i64()).map(|count| requests.saturating_sub(count)),
        "comparable":comparable,
        "input_growth_since_previous":if comparable { previous.as_ref().and_then(|value| value["after"].as_u64()).map(|count| before.input_tokens_before.saturating_sub(count as usize)) } else { None },
        "counting":before.counting,
    });
    let inserted = store.connection.execute(
        "INSERT OR IGNORE INTO chat_compaction_attempts(basis,conversation_id,status,metrics_json,updated_at) VALUES(?1,?2,'completed',?3,?4)",
        rusqlite::params![key,conversation,metrics.to_string(),chrono::Utc::now().to_rfc3339()],
    )?;
    if inserted == 1 {
        super::super::generation::event(store, "projection_compacted", metrics)?;
    }
    Ok(())
}
