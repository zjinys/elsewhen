use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    title: String,
    sections: Vec<Section>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Section {
    heading: String,
    paragraphs: Vec<Paragraph>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Paragraph {
    text: String,
    source_slugs: Vec<String>,
}

pub(crate) fn render(raw: &str, receipts: &[String], english: bool) -> Result<String> {
    anyhow::ensure!(raw.len() <= 64_000, "background_draft_output_limit");
    let draft: Draft = serde_json::from_str(raw).context("background_draft_format_invalid")?;
    anyhow::ensure!(
        heading_valid(&draft.title) && !draft.sections.is_empty() && draft.sections.len() <= 10,
        "background_draft_structure_invalid"
    );
    let values = receipts
        .iter()
        .map(|raw| serde_json::from_str::<serde_json::Value>(raw))
        .collect::<serde_json::Result<Vec<_>>>()?;
    let candidates = values
        .iter()
        .flat_map(|value| {
            value["knowledge_candidates"]
                .as_array()
                .into_iter()
                .flatten()
        })
        .filter_map(|source| Some((source["page_slug"].as_str()?, source["title"].as_str()?)))
        .collect::<std::collections::HashMap<_, _>>();
    let mut body = format!("# {}", draft.title);
    let mut paragraphs = 0;
    for section in draft.sections {
        anyhow::ensure!(
            heading_valid(&section.heading) && !section.paragraphs.is_empty(),
            "background_draft_structure_invalid"
        );
        body.push_str(&format!("\n\n## {}", section.heading));
        for paragraph in section.paragraphs {
            paragraphs += 1;
            anyhow::ensure!(
                paragraphs <= 32
                    && !paragraph.text.trim().is_empty()
                    && paragraph.text.chars().count() <= 1800
                    && !paragraph.text.contains("\n\n")
                    && !paragraph.text.contains("[[")
                    && !paragraph.source_slugs.is_empty()
                    && paragraph.source_slugs.len() <= 8,
                "background_draft_paragraph_invalid"
            );
            let mut seen = HashSet::new();
            let references = paragraph
                .source_slugs
                .iter()
                .map(|slug| {
                    anyhow::ensure!(seen.insert(slug), "background_draft_duplicate_source");
                    let title = candidates
                        .get(slug.as_str())
                        .context("background_draft_source_invalid")?;
                    Ok(format!(
                        "《{}》 [[kb:{slug}]]",
                        title.replace(['\n', '\r'], " ")
                    ))
                })
                .collect::<Result<Vec<_>>>()?
                .join("、");
            let label = if english {
                "Selected-source reference"
            } else {
                "所选资料参考"
            };
            body.push_str(&format!(
                "\n\n- {label}（{references}）：{}",
                paragraph.text
            ));
        }
    }
    anyhow::ensure!(
        body.chars().count() <= 18_000,
        "background_draft_output_limit"
    );
    Ok(body)
}

fn heading_valid(value: &str) -> bool {
    !value.trim().is_empty()
        && value.chars().count() <= 120
        && !value.contains(['\n', '\r'])
        && !value.contains("[[")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_keep_their_actual_source_and_reject_unsourced_or_invented_bindings() {
        let receipts=vec![serde_json::json!({"knowledge_candidates":[{"page_slug":"source/a","title":"作者案例"}]}).to_string()];
        let value = serde_json::json!({"title":"操作参考","sections":[{"heading":"执行与限制","paragraphs":[{
            "text":"本例先核对授权；资料没有说明发布频率。","source_slugs":["source/a"]}]}]});
        let rendered = render(&value.to_string(), &receipts, false).unwrap();
        assert!(rendered.contains("所选资料参考（《作者案例》 [[kb:source/a]]）：本例"));
        for sources in [
            serde_json::json!([]),
            serde_json::json!(["source/invented"]),
            serde_json::json!(["source/a", "source/a"]),
        ] {
            let mut invalid = value.clone();
            invalid["sections"][0]["paragraphs"][0]["source_slugs"] = sources;
            assert!(render(&invalid.to_string(), &receipts, false).is_err());
        }
        let mut invalid = value;
        invalid["sections"][0]["paragraphs"][0]["text"] = "一个动作\n\n没有来源的另一个动作".into();
        assert!(render(&invalid.to_string(), &receipts, false).is_err());
    }
}
