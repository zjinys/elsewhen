//! Explicit obligation cues are a bounded completeness guard, not a semantic
//! parser. Source text stays evidence; generated renderings remain summaries.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Category {
    Condition,
    Limitation,
    Disagreement,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rendering {
    pub source_id: String,
    pub category: Category,
    pub summary: String,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Required {
    pub source_id: String,
    pub start: usize,
    pub end: usize,
    pub text: String,
}

/// Presentation labels and terminal sentence punctuation are not different
/// claims. Never fold internal punctuation, numbers, negation or synonyms.
pub(crate) fn display_text(text: &str) -> String {
    let mut text = text.trim();
    for label in [
        "适用条件：",
        "适用条件:",
        "独有条件：",
        "独有条件:",
        "限制：",
        "限制:",
        "条件：",
        "条件:",
    ] {
        if let Some(rest) = text.strip_prefix(label) {
            text = rest.trim();
            break;
        }
    }
    text.trim_end_matches(['。', ';', '；'])
        .trim_end()
        .to_owned()
}

fn cue(text: &str) -> bool {
    let lower = text.to_lowercase();
    [
        "适用条件",
        "独有条件",
        "前提",
        "限制",
        "例外",
        "禁止",
        "不得",
        "不允许",
        "必须",
        "仅限",
        "仅在",
        "只有",
        "除非",
        "不可",
        "不能保证",
    ]
    .iter()
    .any(|word| lower.contains(word))
        || lower.split(|ch: char| !ch.is_alphabetic()).any(|word| {
            [
                "only",
                "must",
                "unless",
                "prohibited",
                "required",
                "exception",
                "limitations",
                "conditions",
            ]
            .contains(&word)
        })
}

/// Absolute IDs come from the exact span, so chunk and merge validation can
/// recompute them without trusting model-reported coverage or copying originals
/// into the answer. Keep decimal points and URLs within the same sentence.
fn sentences(chars: &[char]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut begin = 0;
    for at in 0..chars.len() {
        let boundary = matches!(chars[at], '。' | '！' | '？' | '\n' | '!' | '?')
            || chars[at] == '.' && (at + 1 == chars.len() || chars[at + 1].is_whitespace());
        if !boundary && at + 1 < chars.len() {
            continue;
        }
        let finish = at + 1;
        let mut left = begin;
        let mut right = finish;
        while left < right && chars[left].is_whitespace() {
            left += 1;
        }
        while right > left && chars[right - 1].is_whitespace() {
            right -= 1;
        }
        if left < right {
            spans.push((left, right));
        }
        begin = finish;
    }
    spans
}

pub(crate) fn required(chars: &[char], start: usize, end: usize) -> Vec<Required> {
    let mut result = Vec::new();
    for (left, right) in sentences(chars) {
        if !cue(&chars[left..right].iter().collect::<String>()) {
            continue;
        }
        for at in (left..right).step_by(256) {
            let finish = (at + 256).min(right);
            if at < start || finish > end {
                continue;
            }
            let text = chars[at..finish].iter().collect::<String>();
            let id = content_hash(&serde_json::json!([at, finish, text]).to_string());
            result.push(Required {
                source_id: id[..16].into(),
                start: at,
                end: finish,
                text,
            });
        }
    }
    result
}

/// End at a stable sentence or fixed span boundary. IDs remain identical when
/// a long sentence crosses provider-sized chunks, including narrower retries.
pub(crate) fn range_end(chars: &[char], start: usize, limit: usize) -> usize {
    if limit == chars.len() {
        return limit;
    }
    sentences(chars)
        .into_iter()
        .flat_map(|(left, right)| {
            (left..right)
                .step_by(256)
                .map(move |at| (at + 256).min(right))
        })
        .filter(|end| *end > start && *end <= limit)
        .max()
        .unwrap_or(limit)
}

pub(crate) fn validate(renderings: &[Rendering], required: &[Required]) -> Result<()> {
    let ids = renderings
        .iter()
        .map(|item| item.source_id.as_str())
        .collect::<HashSet<_>>();
    let expected = required
        .iter()
        .map(|item| item.source_id.as_str())
        .collect::<HashSet<_>>();
    anyhow::ensure!(
        ids == expected && ids.len() == renderings.len(),
        "page_summary_explicit_constraints_missing"
    );
    anyhow::ensure!(
        renderings
            .iter()
            .all(|item| !item.summary.trim().is_empty() && item.summary.chars().count() <= 500),
        "page_summary_constraint_rendering_invalid"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presentation_cleanup_never_folds_scope_negation_numbers_or_internal_punctuation() {
        assert_eq!(
            display_text(" 限制：不能保证涨粉，不得刷粉。 "),
            "不能保证涨粉，不得刷粉"
        );
        assert_ne!(display_text("仅周末发布"), display_text("周末发布"));
        assert_ne!(display_text("1.5天"), display_text("15天"));
        assert_ne!(display_text("可以转载"), display_text("不得转载"));
    }
    #[test]
    fn catalog_tracks_tail_unicode_offsets_and_english_word_boundaries() {
        let body = "介绍日常运营。\n适用条件：已经验证受众且记录7天。限制：禁止刷粉。\n独有条件：仅在周末发布。\nOnly use licensed images. Save 0.5 hours. Must preserve backups. mustard is food.";
        let chars = body.chars().collect::<Vec<_>>();
        let found = required(&chars, 0, chars.len());
        assert_eq!(found.len(), 5);
        assert!(found.iter().any(|item| item.text.contains("周末")));
        for item in &found {
            assert_eq!(
                chars[item.start..item.end].iter().collect::<String>(),
                item.text
            );
        }
        let tail = found
            .iter()
            .find(|item| item.text.contains("Only"))
            .unwrap();
        assert_eq!(
            required(&chars, tail.start, tail.end)[0].source_id,
            tail.source_id
        );
        assert!(found.iter().all(|item| !item.text.contains("mustard")));
        let renders = found
            .iter()
            .map(|item| Rendering {
                source_id: item.source_id.clone(),
                category: Category::Limitation,
                summary: format!("generated: {}", item.text),
            })
            .collect::<Vec<_>>();
        validate(&renders, &found).unwrap();
        assert!(validate(&renders[..renders.len() - 1], &found).is_err());
        let mut duplicates = renders.clone();
        duplicates.push(renders[0].clone());
        assert!(validate(&duplicates, &found).is_err());
    }

    #[test]
    fn long_sentences_have_stable_constraint_ids_across_smaller_chunks() {
        let chars = format!("必须{}仅限周末。", "检查材料".repeat(2000))
            .chars()
            .collect::<Vec<_>>();
        let all = required(&chars, 0, chars.len());
        let mut parts = Vec::new();
        let mut start = 0;
        while start < chars.len() {
            let end = range_end(&chars, start, (start + 900).min(chars.len()));
            assert!(end > start && end - start <= 900);
            parts.extend(required(&chars, start, end));
            start = end;
        }
        assert_eq!(
            parts.iter().map(|item| &item.source_id).collect::<Vec<_>>(),
            all.iter().map(|item| &item.source_id).collect::<Vec<_>>()
        );
        assert!(parts.last().unwrap().text.contains("周末"));
    }
}
