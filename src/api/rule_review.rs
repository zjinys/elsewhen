//! Reconcile applicable rule passages before publishing to the originating input.
use super::*;

pub(super) fn reconcile_rule_review(
    store: &Store,
    provider: &dyn AiProvider,
    review: &crate::storage::rule_triggers::reviews::RuleReview,
    token: &str,
) -> Result<bool> {
    let english = store.run_language()?.response.locale == "en";
    if review.stale {
        let message = if english {
            "The rule basis changed during verification. The earlier answer is still unverified."
        } else {
            "核验期间规则或回复依据已变更，原回复仍待核实。"
        };
        return store.finish_rule_review(review, token, "stale", "basis_changed", Some(message));
    }
    let mut gaps = review.gaps.clone();
    let mut status = "confirmed";
    let mut note = String::new();
    let mut citations = Vec::new();
    let mut relation_error = None;
    if !review.findings.is_empty() {
        let _scope = store.prompt_scope(
            "background_task",
            &format!("rule_review:{}", review.answer_id),
        )?;
        let request=vec![ContextMessage::new("system",store.render_processing_instruction("rule_relationships",&[])?),
            ContextMessage::new("user",serde_json::json!({"question":review.input,"evidence":review.findings,
                "explicit_verification":review.exhaustive,"output_language":store.run_language()?.response.locale}).to_string())];
        let verdict = (|| -> Result<(String, String, Vec<usize>)> {
            let reply = provider.generate_prepared(&|fits| {
                anyhow::ensure!(fits(&request)?, "relationship_evidence_over_budget");
                Ok(request.clone())
            })?;
            anyhow::ensure!(
                reply.tool_calls.is_empty() && reply.finish_reason.as_deref() != Some("length"),
                "incomplete_relationship_reply"
            );
            let data: serde_json::Value =
                serde_json::from_str(crate::knowledge::json_document(&reply.content))?;
            let reviewed = serde_json::from_value::<std::collections::BTreeSet<usize>>(
                data["reviewed"].clone(),
            )?;
            anyhow::ensure!(
                reviewed.iter().copied().eq(0..review.findings.len()),
                "incomplete_relationship_coverage"
            );
            let status = data["status"].as_str().unwrap_or_default();
            anyhow::ensure!(
                matches!(status, "confirmed" | "correction" | "gap"),
                "invalid_relationship_status"
            );
            let note = data["message"].as_str().unwrap_or_default().trim();
            let refs: Vec<usize> = serde_json::from_value(data["citations"].clone())?;
            anyhow::ensure!(
                !note.is_empty()
                    && note.chars().count() <= 1800
                    && !refs.is_empty()
                    && refs.iter().all(|i| *i < review.findings.len()),
                "missing_relationship_evidence"
            );
            if status == "confirmed" {
                let dispositions = data["overrides"].as_array();
                for (index, entry) in review
                    .findings
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e["finding"]["stance"] == "conflicts")
                {
                    let resolved = dispositions.into_iter().flatten().any(|item| {
                        let support = item["by"].as_u64().and_then(|n| usize::try_from(n).ok());
                        item["conflict"].as_u64() == Some(index as u64)
                            && support.is_some_and(|other| {
                                refs.contains(&other)
                                    && review.findings[other]["finding"]["stance"] == "supports"
                                    && review.findings[other]["finding"]["rule"]
                                        != entry["finding"]["rule"]
                            })
                            && item["reason"]
                                .as_str()
                                .is_some_and(|t| !t.trim().is_empty())
                    });
                    anyhow::ensure!(resolved, "unresolved_conflicting_clause");
                }
            }
            Ok((status.into(), note.into(), refs))
        })();
        match verdict {
            Ok((verdict, message, indices)) => {
                status = match verdict.as_str() {
                    "confirmed" => "confirmed",
                    "correction" => "correction",
                    _ => "gap",
                };
                note = message;
                for i in indices {
                    let entry = &review.findings[i];
                    let rule = &entry["finding"]["rule"];
                    citations.push(format!(
                        "{} [{}..{}] «{}»",
                        entry["rule_id"].as_str().unwrap_or_default(),
                        rule["start"],
                        rule["end"],
                        rule["quote"].as_str().unwrap_or_default()
                    ));
                }
            }
            Err(error) => {
                relation_error = Some(error.to_string());
                gaps.push(if english {
                    format!("Cross-check of {} cited passages", review.findings.len())
                } else {
                    format!("{} 处已定位条款之间的关系待核实", review.findings.len())
                });
            }
        }
    }
    if !gaps.is_empty() {
        status = "gap";
        // A statement based on only the available passages cannot resolve the original question.
        note = if english {
            format!(
                "Rule verification is incomplete. Outstanding ranges: {}",
                gaps.join(", ")
            )
        } else {
            format!("规则核验尚有缺口。待核实范围为 {}", gaps.join("、"))
        };
    } else if note.is_empty() && review.exhaustive {
        note = if english {
            format!(
                "Checked {} active rules. No applicable clause was identified for this question.",
                review.rule_count
            )
        } else {
            format!(
                "已核对 {} 条生效规则，未找到适用于这个问题的条款。",
                review.rule_count
            )
        };
    }
    if status == "gap" && citations.is_empty() && !review.findings.is_empty() {
        note.push_str(if english {
            "\nLocated passages (relationship unresolved):"
        } else {
            "\n已定位原文，条款间关系仍待核实："
        });
        for entry in review.findings.iter().take(4) {
            let rule = &entry["finding"]["rule"];
            citations.push(format!(
                "{} [{}..{}] «{}»",
                entry["rule_id"].as_str().unwrap_or_default(),
                rule["start"],
                rule["end"],
                rule["quote"].as_str().unwrap_or_default()
            ));
        }
    }
    if !citations.is_empty() {
        note.push_str("\n\n");
        note.push_str(&citations.join("\n"));
    }
    let publish = (review.exhaustive || status != "confirmed").then_some(note.as_str());
    let detail=serde_json::json!({"rule_count":review.rule_count,"findings":review.findings.len(),"gaps":gaps,"relationship_error":relation_error,"citations":citations}).to_string();
    store.finish_rule_review(review, token, status, &detail, publish)
}
