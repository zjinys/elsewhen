//! Body claims are checked separately from mechanically preserved conditions.
use super::*;

pub(crate) const QUALIFICATIONS_ZH: &str = "资料中的适用条件与限制（生成摘要，分别归属各来源）：";
pub(crate) const QUALIFICATIONS_EN: &str = "Source conditions from generated summaries:";

pub(crate) fn body(answer: &str) -> &str {
    answer
        .split(QUALIFICATIONS_ZH)
        .next()
        .unwrap_or(answer)
        .split(QUALIFICATIONS_EN)
        .next()
        .unwrap_or(answer)
        .trim_end()
}

#[derive(Debug, Serialize)]
pub(crate) struct Statement {
    pub statement_id: String,
    pub text: String,
}

pub(crate) fn statements(answer: &str) -> Result<Vec<Statement>> {
    let mut items = Vec::new();
    for (line, text) in body(answer).lines().enumerate() {
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        // Keep every line complete. A long paragraph cannot silently become a
        // shorter claim or disappear from review to make the request fit.
        anyhow::ensure!(
            text.chars().count() <= 1200 && items.len() < 48,
            "knowledge_answer_statement_review_limit"
        );
        let hash = content_hash(&serde_json::json!([line, text]).to_string());
        items.push(Statement {
            statement_id: hash[..16].into(),
            text: text.into(),
        });
    }
    anyhow::ensure!(!items.is_empty(), "knowledge_answer_body_missing");
    Ok(items)
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Support {
    Supported,
    Unsupported,
    NotAClaim,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Scope {
    SourceCase,
    UserRecommendation,
    PlatformPolicy,
    UniversalClaim,
    Organization,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Check {
    pub statement_id: String,
    pub status: Support,
    pub scope: Scope,
    pub source_slugs: Vec<String>,
    pub evidence_ids: Vec<String>,
    pub explanation: String,
}

fn strings(value: &serde_json::Value, output: &mut Vec<String>) {
    match value {
        serde_json::Value::String(text) => output.push(text.clone()),
        serde_json::Value::Array(items) => {
            for item in items {
                strings(item, output);
            }
        }
        serde_json::Value::Object(items) => {
            for item in items.values() {
                strings(item, output);
            }
        }
        _ => (),
    }
}

/// Only the actually supplied generated prose or verified excerpts count as a
/// quote basis. A title, URL, slug or generic coverage label is not evidence.
fn evidence(receipts: &[String], slug: &str) -> Result<Vec<(&'static str, String)>> {
    let mut result = Vec::new();
    for raw in receipts {
        let value: serde_json::Value = serde_json::from_str(raw)?;
        for page in value["knowledge_page_summaries"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if page["page_slug"] == slug {
                for field in [
                    "core",
                    "steps",
                    "conditions",
                    "limitations",
                    "disagreements",
                ] {
                    let mut snippets = Vec::new();
                    strings(&page["summary"][field], &mut snippets);
                    result.extend(snippets.into_iter().map(|text| ("generated_summary", text)));
                }
            }
        }
        let tree = &value["knowledge_summary_tree"];
        if tree["source_slugs"]
            .as_array()
            .is_some_and(|sources| sources.iter().any(|source| source == slug))
        {
            let mut snippets = Vec::new();
            strings(&tree["summary"], &mut snippets);
            result.extend(snippets.into_iter().map(|text| ("generated_summary", text)));
        }
        for item in value["knowledge_summary_constraints"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if item["source_slugs"]
                .as_array()
                .is_some_and(|sources| sources.iter().any(|source| source == slug))
            {
                let mut snippets = Vec::new();
                strings(&item["text"], &mut snippets);
                result.extend(snippets.into_iter().map(|text| ("generated_summary", text)));
            }
        }
        for item in value["verification_excerpts"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if item["page_slug"] == slug {
                let mut snippets = Vec::new();
                strings(&item["text"], &mut snippets);
                result.extend(snippets.into_iter().map(|text| ("verbatim_original", text)));
            }
        }
    }
    Ok(result)
}

#[derive(Debug, Serialize)]
pub(crate) struct Evidence {
    pub evidence_id: String,
    pub page_slug: String,
    pub kind: &'static str,
    pub text: String,
}

pub(crate) fn catalog(receipts: &[String], sources: &HashSet<&str>) -> Result<Vec<Evidence>> {
    // Review IDs are local to this immutable receipt set. Grouping by source
    // makes shared restrictions distinguishable without copying opaque hashes.
    let mut ordered_sources = sources.iter().copied().collect::<Vec<_>>();
    ordered_sources.sort_unstable();
    let mut entries = Vec::new();
    for (source_index, slug) in ordered_sources.into_iter().enumerate() {
        let snippets = evidence(receipts, slug)?
            .into_iter()
            .filter(|(_, text)| !text.trim().is_empty())
            .collect::<std::collections::BTreeSet<_>>();
        for (evidence_index, (kind, text)) in snippets.into_iter().enumerate() {
            entries.push(Evidence {
                evidence_id: format!("s{}e{}", source_index + 1, evidence_index + 1),
                page_slug: slug.into(),
                kind,
                text,
            });
        }
    }
    Ok(entries)
}

pub(crate) fn validate(
    checks: &[Check],
    expected: &[Statement],
    receipts: &[String],
    sources: &HashSet<&str>,
) -> Result<()> {
    let catalog = catalog(receipts, sources)?;
    let ids = checks
        .iter()
        .map(|item| item.statement_id.as_str())
        .collect::<HashSet<_>>();
    anyhow::ensure!(
        checks.len() == expected.len()
            && ids.len() == checks.len()
            && expected
                .iter()
                .all(|item| ids.contains(item.statement_id.as_str())),
        "knowledge_answer_statements_incomplete"
    );
    let mut binding_errors = Vec::new();
    for item in checks {
        anyhow::ensure!(
            !item.explanation.trim().is_empty()
                && item.explanation.chars().count() <= 200
                && item
                    .source_slugs
                    .iter()
                    .all(|slug| sources.contains(slug.as_str()))
                && item.source_slugs.iter().collect::<HashSet<_>>().len()
                    == item.source_slugs.len()
                && item.evidence_ids.len() <= 12
                && item.evidence_ids.iter().collect::<HashSet<_>>().len()
                    == item.evidence_ids.len(),
            "knowledge_answer_statement_invalid"
        );
        let mut referenced = HashSet::new();
        for id in &item.evidence_ids {
            if let Some(entry) = catalog.iter().find(|entry| entry.evidence_id == *id) {
                referenced.insert(entry.page_slug.as_str());
            } else {
                binding_errors.push(
                    serde_json::json!({"statement_id":item.statement_id,"unknown_evidence_id":id}),
                );
            }
        }
        let declared = item
            .source_slugs
            .iter()
            .map(String::as_str)
            .collect::<HashSet<_>>();
        if !referenced.is_subset(&declared)
            || (item.status == Support::Supported && referenced != declared)
        {
            let mut actual = referenced.iter().copied().collect::<Vec<_>>();
            actual.sort_unstable();
            binding_errors.push(serde_json::json!({"statement_id":item.statement_id,
                "declared_source_slugs":item.source_slugs,"actual_sources_of_supplied_evidence_ids":actual,
                "required_fix":"Choose valid evidence IDs for the WHOLE statement, then copy their exact source union into source_slugs; an unsupported statement needs no invented evidence."}));
        }
        match item.status {
            Support::Supported => {
                anyhow::ensure!(
                    !item.evidence_ids.is_empty(),
                    "knowledge_answer_statement_support_missing"
                );
            }
            Support::NotAClaim => anyhow::ensure!(
                item.evidence_ids.is_empty()
                    && item.source_slugs.is_empty()
                    && item.scope == Scope::Organization,
                "knowledge_answer_nonclaim_has_evidence"
            ),
            Support::Unsupported => (),
        }
    }
    anyhow::ensure!(
        binding_errors.is_empty(),
        "knowledge_answer_statement_evidence_binding_invalid: {}",
        serde_json::to_string(&binding_errors)?
    );
    Ok(())
}

#[cfg(test)]
pub(crate) fn fixture_checks(items: &[Statement]) -> Vec<serde_json::Value> {
    // Protocol fixture only; a real provider separately evaluates entailment.
    items.iter().map(|item|serde_json::json!({"statement_id":item.statement_id,"status":"not_a_claim","scope":"organization",
        "source_slugs":[],"evidence_ids":[],"explanation":"protocol fixture, no semantic assertion"})).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_body_paragraph_survives_and_appendix_cannot_hide_a_new_causal_claim() {
        let draft = format!(
            "# 教程\n先复盘。\n定期分析可保证互动增加。\n\n{QUALIFICATIONS_ZH}\n- [[kb:a]]：禁止刷粉"
        );
        let rows = statements(&draft).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2].text, "定期分析可保证互动增加。");
        assert!(rows.iter().all(|row| !row.text.contains("刷粉")));
        assert_eq!(
            statements("# 教程\n先复盘。\n定期分析可保证互动增加。").unwrap()[2].statement_id,
            rows[2].statement_id
        );
        assert!(statements(&"长段落".repeat(401)).is_err());
        assert!(
            statements(
                &(0..49)
                    .map(|i| format!("{i}段"))
                    .collect::<Vec<_>>()
                    .join("\n")
            )
            .is_err()
        );
    }

    #[test]
    fn evidence_ids_bind_actual_text_and_each_declared_source_without_metadata() {
        let rows = statements("本人拍摄限制只是该作者的做法。").unwrap();
        let receipt=serde_json::json!({"knowledge_candidates":[{"page_slug":"a","title":"平台规定","sources":[{"locator":"https://example.com"}]}],
            "knowledge_page_summaries":[{"page_slug":"a","summary":{"core":"作者的个案","limitations":["只可使用本人拍摄图片"]}},
                {"page_slug":"b","summary":{"core":"另一来源没有这一规定"}}]}).to_string();
        let sources = HashSet::from(["a", "b"]);
        let entries = catalog(std::slice::from_ref(&receipt), &sources).unwrap();
        assert!(
            !entries
                .iter()
                .any(|entry| entry.text == "平台规定" || entry.text == "https://example.com")
        );
        let reordered =
            catalog(std::slice::from_ref(&receipt), &HashSet::from(["b", "a"])).unwrap();
        assert_eq!(
            entries
                .iter()
                .map(|entry| (&entry.evidence_id, &entry.page_slug, &entry.text))
                .collect::<Vec<_>>(),
            reordered
                .iter()
                .map(|entry| (&entry.evidence_id, &entry.page_slug, &entry.text))
                .collect::<Vec<_>>()
        );
        assert!(
            entries
                .iter()
                .filter(|entry| entry.page_slug == "a")
                .all(|entry| entry.evidence_id.starts_with("s1e"))
        );
        let id = entries
            .iter()
            .find(|entry| entry.text == "只可使用本人拍摄图片")
            .unwrap()
            .evidence_id
            .clone();
        let mut check = Check {
            statement_id: rows[0].statement_id.clone(),
            status: Support::Supported,
            scope: Scope::SourceCase,
            source_slugs: vec!["a".into()],
            evidence_ids: vec![id],
            explanation: "case-scoped paraphrase".into(),
        };
        validate(
            std::slice::from_ref(&check),
            &rows,
            std::slice::from_ref(&receipt),
            &sources,
        )
        .unwrap();
        check.source_slugs.push("b".into());
        assert!(
            validate(
                std::slice::from_ref(&check),
                &rows,
                std::slice::from_ref(&receipt),
                &sources
            )
            .is_err()
        );
        check.source_slugs = vec!["a".into()];
        check.evidence_ids = vec!["unknown".into()];
        assert!(
            validate(
                std::slice::from_ref(&check),
                &rows,
                std::slice::from_ref(&receipt),
                &sources
            )
            .is_err()
        );
        check.status = Support::Unsupported;
        check.evidence_ids.clear();
        validate(
            std::slice::from_ref(&check),
            &rows,
            std::slice::from_ref(&receipt),
            &sources,
        )
        .unwrap();
        check.status = Support::Supported;
        assert!(
            validate(
                std::slice::from_ref(&check),
                &rows,
                std::slice::from_ref(&receipt),
                &sources
            )
            .is_err(),
            "a negative finding may have no evidence; a support pass cannot"
        );
        assert!(validate(&[], &rows, &[receipt], &sources).is_err());
    }
}
