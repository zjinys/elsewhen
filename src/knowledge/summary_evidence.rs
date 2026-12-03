//! Source-qualified generated conditions shared by page and tree receipts.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Condition {
    pub field: String,
    pub text: String,
    pub source_slugs: Vec<String>,
}

/// Merge identical generated statements only. Similar wording or opposite
/// polarity is never assumed equivalent, and every supporting source survives.
pub(crate) fn conditions(value: &serde_json::Value) -> Result<Vec<Condition>> {
    let mut grouped = BTreeMap::<(String, String), BTreeSet<String>>::new();
    for page in value["knowledge_page_summaries"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let Some(slug) = page["page_slug"].as_str() else {
            continue;
        };
        for field in ["conditions", "limitations", "disagreements"] {
            for text in page["summary"][field]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| item.as_str())
            {
                grouped
                    .entry((field.into(), text.into()))
                    .or_default()
                    .insert(slug.into());
            }
        }
    }
    if let Some(items) = value.get("knowledge_summary_constraints") {
        for item in serde_json::from_value::<Vec<Condition>>(items.clone())? {
            anyhow::ensure!(
                ["conditions", "limitations", "disagreements"].contains(&item.field.as_str())
                    && !item.text.trim().is_empty()
                    && !item.source_slugs.is_empty(),
                "knowledge_summary_constraint_invalid"
            );
            grouped
                .entry((item.field, item.text))
                .or_default()
                .extend(item.source_slugs);
        }
    }
    Ok(grouped
        .into_iter()
        .map(|((field, text), slugs)| Condition {
            field,
            text,
            source_slugs: slugs.into_iter().collect(),
        })
        .collect())
}

pub(crate) fn reference(value: &serde_json::Value, slug: &str) -> serde_json::Value {
    if let Some(source) = value["knowledge_candidates"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|item| item["page_slug"] == slug)
    {
        return serde_json::json!({"page_slug":slug,"source_title":source["title"],"source_references":source["sources"],
            "content_hash":source["content_hash"],"wiki_citation":format!("[[kb:{slug}]]")});
    }
    value["knowledge_page_summaries"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|item| item["page_slug"] == slug)
        .map(|item| {
            serde_json::json!({"page_slug":slug,"source_title":item["source_title"],
            "source_references":item["source_references"],"content_hash":item["content_hash"],
            "wiki_citation":format!("[[kb:{slug}]]")})
        })
        .unwrap_or(serde_json::Value::Null)
}

pub(crate) fn table(receipts: &[String]) -> Result<Vec<serde_json::Value>> {
    let mut grouped = BTreeMap::<(String, String), BTreeMap<String, serde_json::Value>>::new();
    for raw in receipts {
        let value: serde_json::Value = serde_json::from_str(raw)?;
        for item in conditions(&value)? {
            let sources = grouped.entry((item.field, item.text)).or_default();
            for slug in item.source_slugs {
                let fresh = reference(&value, &slug);
                anyhow::ensure!(
                    sources.get(&slug).is_none_or(|old| *old == fresh),
                    "knowledge_summary_constraint_source_versions_conflict"
                );
                sources.insert(slug, fresh);
            }
        }
    }
    Ok(grouped.into_iter().map(|((field,text),sources)|{
        let slugs=sources.keys().cloned().collect::<Vec<_>>();
        let id=content_hash(&serde_json::json!([field,text,sources.into_values().collect::<Vec<_>>()]).to_string());
        serde_json::json!({"constraint_id":&id[..16],"page_slug":slugs[0],"source_slugs":slugs,"field":field,"text":text})
    }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_subset_receipts_union_exact_conditions_but_conflicting_source_versions_fail() {
        let full = serde_json::json!({"knowledge_candidates":[{"page_slug":"a","title":"A","content_hash":"v1","sources":[]},
            {"page_slug":"b","title":"B","content_hash":"v1","sources":[]}],"knowledge_summary_constraints":[
            {"field":"limitations","text":"不能保证涨粉","source_slugs":["a","b"]}]});
        let mut subset = serde_json::json!({"knowledge_candidates":[full["knowledge_candidates"][0]],
            "knowledge_summary_constraints":[{"field":"limitations","text":"不能保证涨粉","source_slugs":["a"]}]});
        assert_eq!(
            table(&[full.to_string(), subset.to_string()]).unwrap(),
            table(&[full.to_string()]).unwrap()
        );
        subset["knowledge_candidates"][0]["content_hash"] = "v2".into();
        assert!(
            table(&[full.to_string(), subset.to_string()]).is_err(),
            "never combine contradictory version receipts into one condition basis"
        );
    }
    #[test]
    fn exact_conditions_group_sources_without_folding_polarity_or_individual_scope() {
        let value = serde_json::json!({"knowledge_candidates":[
            {"page_slug":"a","title":"来源a","content_hash":"a-version","sources":[]},
            {"page_slug":"b","title":"来源b","content_hash":"b-version","sources":[]}],"knowledge_page_summaries":[
            {"page_slug":"a","summary":{"conditions":["仅周末发布"],"limitations":["禁止刷粉"],"disagreements":["作者声称可日更"]}},
            {"page_slug":"b","summary":{"conditions":["每天发布"],"limitations":["禁止刷粉"],"disagreements":["作者建议每周发布"]}}
        ]});
        let grouped = conditions(&value).unwrap();
        let shared = grouped.iter().find(|item| item.text == "禁止刷粉").unwrap();
        assert_eq!(shared.source_slugs, vec!["a", "b"]);
        assert_eq!(
            grouped
                .iter()
                .find(|item| item.text == "仅周末发布")
                .unwrap()
                .source_slugs,
            vec!["a"]
        );
        assert_eq!(
            grouped
                .iter()
                .filter(|item| item.field == "disagreements")
                .count(),
            2
        );
        let tree = serde_json::json!({"knowledge_candidates":value["knowledge_candidates"],"knowledge_summary_constraints":grouped});
        let original_table = table(&[value.to_string()]).unwrap();
        let tree_table = table(&[tree.to_string()]).unwrap();
        assert_eq!(
            original_table, tree_table,
            "both receipt forms use the same source-qualified evidence contract"
        );
    }
}
