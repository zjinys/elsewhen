use super::{ContextMessage, SegmentOrigin, SegmentPurpose};
use crate::storage::{Store, personal_memory::Claim};
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::HashSet;

fn hash(text: &str) -> String {
    crate::storage::knowledge::content_hash(text)
}

fn payload(text: &str) -> Option<Value> {
    serde_json::from_str(text.get(text.find('{')?..)?).ok()
}

pub(crate) fn complete_rule_memory_hash(rule: &Value) -> Option<String> {
    let content = rule["content"].as_str()?;
    let length = content.chars().count();
    if rule["id"].as_str()?.is_empty()
        || rule["start"] != 0
        || rule["end"] != length
        || rule["total"] != length
        || rule["body_hash"].as_str()? != hash(content)
    {
        return None;
    }
    Some(hash(content.trim()))
}

fn identity(claim: &Claim) -> String {
    format!("personal-memory:{}:{}", claim.id, claim.version)
}

pub(crate) fn supplied(store: &Store, context: &[ContextMessage]) -> Vec<Claim> {
    context
        .iter()
        .filter(|message| message.segment.purpose == SegmentPurpose::PersonalMemory)
        .filter_map(|message| payload(&message.content))
        .filter_map(|value| store.memory_claim(value["id"].as_str()?).ok().flatten())
        .collect()
}

pub(crate) fn refresh(
    store: &Store,
    conversation: &str,
    context: &mut Vec<ContextMessage>,
) -> Result<()> {
    context.retain(|message| message.segment.purpose != SegmentPurpose::PersonalMemory);
    let stale = store
        .render_context_instruction("memory_stale", &[])
        .unwrap_or_else(|_| {
            "Historical evidence is unavailable or superseded. Recheck current sources.".into()
        });
    let messages = super::history::messages(store, conversation)?;
    let mut suppressed = HashSet::new();
    let mut suppress_turn = false;
    for message in messages.iter() {
        if message.role == "user" {
            suppress_turn = store.memory_message_suppressed(&message.id)?;
        }
        if suppress_turn {
            suppressed.insert(hash(&message.id));
        }
    }
    let mut in_suppressed_turn = false;
    let last_user = context.iter().rposition(|message| message.role == "user");
    for (position, message) in context.iter_mut().enumerate() {
        if message.role == "user" {
            in_suppressed_turn = Some(position) != last_user
                && message
                    .segment
                    .identity_hash
                    .as_ref()
                    .is_some_and(|id| suppressed.contains(id));
        }
        let mut invalid =
            in_suppressed_turn && message.segment.origin == SegmentOrigin::StoredMessage;
        if message.segment.purpose == SegmentPurpose::Summary && !suppressed.is_empty() {
            invalid = true;
        }
        if matches!(message.role.as_str(), "system" | "tool") {
            if let Some(value) = payload(&message.content) {
                if value["narrative_memory"] == true && !store.narrative_context_current(&value)? {
                    invalid = true;
                }
            }
            for citation in crate::knowledge::candidates_in_context(std::slice::from_ref(message)) {
                if (!crate::knowledge::select::explicit_read_receipt(message)
                    && !store.memory_page_auto_current(&citation.page_slug)?)
                    || (message.segment.identity_hash.as_deref()
                        == Some(hash("user-cognition-profile").as_str())
                        && !store
                            .memory_page_background_current(&citation.page_slug, conversation)?)
                {
                    invalid = true;
                }
            }
        }
        if matches!(message.role.as_str(), "system" | "tool")
            && message.content.contains("\"memory_claims\"")
        {
            if let Some(mut value) = payload(&message.content) {
                if let Some(claims) = value["memory_claims"].as_array_mut() {
                    claims.retain(|claim| {
                        store
                            .memory_claim(claim["id"].as_str().unwrap_or(""))
                            .ok()
                            .flatten()
                            .is_some_and(|current| {
                                current.version == claim["version"].as_i64().unwrap_or(0)
                                    && (!current.excluded
                                        || store.memory_inspection_current(claim).unwrap_or(false))
                                    && store.memory_goal_context_current(claim).unwrap_or(false)
                                    && !matches!(current.state.as_str(), "deleted" | "dismissed")
                                    && store.memory_validity(&current).ok() == Some("current")
                            })
                    });
                    let prefix = message.content.find('{').unwrap_or(0);
                    message.content = format!("{}{}", &message.content[..prefix], value);
                }
            } else {
                invalid = true;
            }
        }
        if invalid {
            message.content = stale.clone();
        }
        message.segment.version = hash(&message.content);
    }
    if let Some(message) = store.narrative_context(conversation)? {
        context.push(message);
    }
    Ok(())
}

pub(crate) fn current(store: &Store, context: &[ContextMessage]) -> Result<bool> {
    for message in context {
        if message.segment.origin == SegmentOrigin::Rules
            && message.segment.purpose == SegmentPurpose::ToolResult
        {
            if let Some(value) = payload(&message.content) {
                if let Some(rules) = value["active_rules"].as_array() {
                    let active = store.list_active_rules()?;
                    if rules.iter().any(|rule| {
                        !active.iter().any(|current| {
                            let (Some(start), Some(end)) =
                                (rule["start"].as_u64(), rule["end"].as_u64())
                            else {
                                return false;
                            };
                            let total = current.content.chars().count() as u64;
                            start <= end
                                && end <= total
                                && rule["total"].as_u64() == Some(total)
                                && rule["body_hash"].as_str()
                                    == Some(
                                        crate::storage::knowledge::content_hash(&current.content)
                                            .as_str(),
                                    )
                                && rule["id"].as_str() == Some(current.id.as_str())
                                && rule["content"].as_str()
                                    == Some(
                                        current
                                            .content
                                            .chars()
                                            .skip(start as usize)
                                            .take((end - start) as usize)
                                            .collect::<String>()
                                            .as_str(),
                                    )
                        })
                    }) {
                        return Ok(false);
                    }
                }
            }
        }
        if !matches!(message.role.as_str(), "system" | "tool") {
            continue;
        }
        if let Some(value) = payload(&message.content) {
            if value["narrative_memory"] == true && !store.narrative_context_current(&value)? {
                return Ok(false);
            }
        }
        let candidates = crate::knowledge::candidates_in_context(std::slice::from_ref(message));
        let explicit = if crate::knowledge::select::explicit_read_receipt(message) {
            candidates.as_slice()
        } else {
            &[]
        };
        if crate::knowledge::select::current_candidates_scoped(store, &candidates, explicit)?.len()
            != candidates.len()
        {
            return Ok(false);
        }
        for citation in candidates {
            if !crate::knowledge::select::explicit_read_receipt(message)
                && !store.memory_page_auto_current(&citation.page_slug)?
            {
                return Ok(false);
            }
            if let Some(snapshot) = &store.conversation_snapshot {
                if message.segment.identity_hash.as_deref()
                    == Some(hash("user-cognition-profile").as_str())
                    && !store.memory_page_background_current(
                        &citation.page_slug,
                        &snapshot.conversation_id,
                    )?
                {
                    return Ok(false);
                }
            }
        }
        if message.segment.identity_hash.as_deref() == Some(hash("today-recorded-events").as_str())
        {
            if let Some(snapshot) = &store.conversation_snapshot {
                if super::today_memory_background(store, &snapshot.conversation_id)?
                    .is_none_or(|current| current.content != message.content)
                {
                    return Ok(false);
                }
            }
        }
        if let Some(value) = payload(&message.content) {
            for event in value["events"].as_array().into_iter().flatten() {
                let Some(id) = event["event_id"].as_str() else {
                    return Ok(false);
                };
                if !store.recordable_event(id)?
                    || !store.memory_event_visible(id)?
                    || store.memory_source_suppressed("event", id)?
                {
                    return Ok(false);
                }
            }
        }
        if message.content.contains("\"memory_claims\"") {
            let Some(value) = payload(&message.content) else {
                return Ok(false);
            };
            for value in value["memory_claims"].as_array().into_iter().flatten() {
                let Some(claim) = store.memory_claim(value["id"].as_str().unwrap_or(""))? else {
                    return Ok(false);
                };
                if claim.version != value["version"].as_i64().unwrap_or(0)
                    || (claim.excluded && !store.memory_inspection_current(value)?)
                    || !store.memory_goal_context_current(value)?
                    || matches!(claim.state.as_str(), "deleted" | "dismissed")
                    || store.memory_validity(&claim)? != "current"
                {
                    return Ok(false);
                }
            }
        }
    }
    if let Some(snapshot) = &store.conversation_snapshot {
        if !super::history::context_current(store, &snapshot.conversation_id, context)? {
            return Ok(false);
        }
        let last_user = context.iter().rposition(|message| message.role == "user");
        let mut suppressed = std::collections::HashMap::new();
        let mut in_suppressed_turn = false;
        for message in snapshot.messages.iter() {
            if message.role == "user" {
                in_suppressed_turn = store.memory_message_suppressed(&message.id)?;
            }
            if in_suppressed_turn {
                suppressed.insert(hash(&message.id), hash(&message.content));
            }
        }
        let stale = store
            .render_context_instruction("memory_stale", &[])
            .unwrap_or_else(|_| {
                "Historical evidence is unavailable or superseded. Recheck current sources.".into()
            });
        if !suppressed.is_empty()
            && context.iter().any(|message| {
                message.segment.purpose == SegmentPurpose::Summary && message.content != stale
            })
        {
            return Ok(false);
        }
        if context.iter().enumerate().any(|(position, message)| {
            Some(position) != last_user
                && message.segment.origin == SegmentOrigin::StoredMessage
                && message.segment.identity_hash.as_ref().is_some_and(|id| {
                    suppressed
                        .get(id)
                        .is_some_and(|content| content == &hash(&message.content))
                })
        }) {
            return Ok(false);
        }
    }
    for message in context
        .iter()
        .filter(|message| message.segment.purpose == SegmentPurpose::PersonalMemory)
    {
        let Some(value) = payload(&message.content) else {
            return Ok(false);
        };
        if value["narrative_memory"] == true {
            if !store.narrative_context_current(&value)? {
                return Ok(false);
            }
            continue;
        }
        let Some(claim) = store.memory_claim(value["id"].as_str().unwrap_or(""))? else {
            return Ok(false);
        };
        if claim.state != "active"
            || claim.excluded
            || !store.memory_goal_context_current(&value)?
            || claim.version != value["version"].as_i64().unwrap_or(0)
            || claim.confirmed_hash.as_deref() != Some(&claim.body_hash)
            || store.memory_validity(&claim)? != "current"
        {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn budget_receipts(
    store: &Store,
    context: &[ContextMessage],
    request: &str,
    logical_request: &str,
    attempt: u32,
    report: &crate::ai::budget::BudgetReport,
) -> Result<()> {
    if report.outcome != "ready" {
        return Ok(());
    }
    for claim in supplied(store, context) {
        let included = report.segments.iter().any(|segment| {
            segment.segment.identity_hash.as_deref() == Some(hash(&identity(&claim)).as_str())
                && segment.tokens_after > 0
                && segment.omission_reason.is_none()
        });
        if !included
            && report.segments.iter().any(|segment| {
                segment.segment.identity_hash.as_deref() == Some(hash(&identity(&claim)).as_str())
                    && segment.omission_reason == Some("duplicate_active_rule")
            })
        {
            let supporting_rules: Vec<_> = context
                .iter()
                .enumerate()
                .filter(|(index, message)| {
                    message.segment.origin == SegmentOrigin::Rules
                        && message.segment.purpose == SegmentPurpose::ToolResult
                        && report.segments.iter().any(|s| {
                            s.segment_id == *index
                                && s.tokens_after > 0
                                && s.omission_reason.is_none()
                        })
                })
                .filter_map(|(_, message)| payload(&message.content))
                .filter_map(|value| {
                    let rules: Vec<_> = value["active_rules"]
                        .as_array()?
                        .iter()
                        .filter(|rule| {
                            complete_rule_memory_hash(rule).as_deref()
                                == Some(claim.body_hash.as_str())
                        })
                        .cloned()
                        .collect();
                    (!rules.is_empty()).then_some(rules)
                })
                .collect();
            store.connection.execute(
                "INSERT INTO knowledge_background_runs(id,task,input_key,status,started_at,finished_at,detail,result_count)
                 VALUES(?1,'memory-injection-dedup',?2,'succeeded',?3,?3,?4,1)
                 ON CONFLICT(id) DO NOTHING",
                rusqlite::params![format!("{request}:{attempt}:{}",claim.id),format!("{}:{}",claim.id,claim.version),chrono::Utc::now().to_rfc3339(),
                    json!({"reason":"duplicate_active_rule","claim_version":claim.version,"request_id":logical_request,
                    "rules":supporting_rules}).to_string()],
            )?;
        }
        if included {
            store.memory_receipt(
                logical_request,
                &format!("{request}:{attempt}"),
                &claim,
                "injected",
                "prepared",
            )?;
        }
    }
    Ok(())
}
