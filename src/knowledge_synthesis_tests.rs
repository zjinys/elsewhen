// 合成工具（knowledge::synthesis）：选页、分块、分批提取、逐字校验与装配。

use crate::knowledge::synthesis::{Channel, Request, synthesize};

/// 铺垫句与标记句都是 10 个字符，6000 字符的分块边界正好落在句子之间。
const FILLER: &str = "这是一句铺垫的话呀。";
const LIMIT: &str = "限制甲：失败要回滚。";
const DATA: &str = "数据乙：重试三次整。";
const COUNTER: &str = "反例丙：批量不回滚。";

/// `sentences` 句的长文，把指定位置换成标记句。
fn manual(sentences: usize, marks: &[(usize, &str)]) -> String {
    (0..sentences)
        .map(|index| {
            marks
                .iter()
                .find(|(at, _)| *at == index)
                .map_or(FILLER, |(_, text)| *text)
        })
        .collect()
}

/// 按片段内容作答的提取模型：把片段里含指定标记的整句逐字摘出来。
#[derive(Default)]
struct Extractor {
    /// 额外附带一条原文里没有的引文。
    fabricate: bool,
    /// 第几次请求失败（从 1 数），0 = 不失败。
    fail_on: usize,
    /// 每次请求都失败。
    fail_all: bool,
    /// 第一次回复不是 JSON。
    malformed_first: bool,
    max_prompt_chars: Option<usize>,
    root_summary: Option<String>,
    /// 第一次请求就报「已停止」。
    stopped: bool,
    calls: std::cell::Cell<usize>,
    prompts: std::cell::RefCell<Vec<String>>,
}

impl AiProvider for Extractor {
    fn generate_reply_with_tools(
        &self,
        messages: Vec<ContextMessage>,
        _: Option<&[ToolSpec]>,
    ) -> Result<AiReply> {
        self.calls.set(self.calls.get() + 1);
        if let Some(limit) = self.max_prompt_chars {
            let size = messages
                .iter()
                .map(|message| message.content.chars().count())
                .sum::<usize>();
            anyhow::ensure!(size <= limit, "fixture context window exceeded");
        }
        if self.stopped {
            return Err(crate::storage::chat_runs::ChatRunStopped.into());
        }
        anyhow::ensure!(
            !self.fail_all && self.calls.get() != self.fail_on,
            "upstream unavailable"
        );
        if self.malformed_first && self.calls.get() == 1 {
            return Ok(AiReply::text("抱歉，我先说明一下思路。"));
        }
        if let Some(reply) = crate::knowledge::query_summary::fixture_reply(&messages) {
            return Ok(reply);
        }
        let prompt = messages
            .iter()
            .find(|message| message.role == "user")
            .unwrap()
            .content
            .clone();
        if let Some(group) = prompt
            .split_once("<summary_group>")
            .map(|(_, tail)| tail.split("</summary_group>").next().unwrap_or_default())
        {
            let pages: Vec<serde_json::Value> = serde_json::from_str(group).unwrap_or_default();
            let page_summaries = pages
                .iter()
                .map(|page| {
                    serde_json::json!({
                        "page":page["page_slug"],
                        "summary":"页级归纳：保留条件、结论和冲突。"
                    })
                })
                .collect::<Vec<_>>();
            self.prompts.borrow_mut().push(prompt);
            return Ok(AiReply::text(
                serde_json::json!({
                    "page_summaries":page_summaries,
                    "group_summary":"组级归纳：比较共同做法与适用条件。"
                })
                .to_string(),
            ));
        }
        if prompt.contains("<root_groups>") {
            self.prompts.borrow_mut().push(prompt);
            return Ok(AiReply::text(
                serde_json::json!({
                    "root_summary":self.root_summary.as_deref().unwrap_or("根摘要：综合组间共识、差异和适用条件。")
                })
                .to_string(),
            ));
        }
        let mut evidence = Vec::new();
        for (id, block) in prompt.split("<chunk id=\"").skip(1).enumerate() {
            let body = block.split_once(">\n").unwrap().1;
            let body = body.split("\n</chunk>").next().unwrap();
            for sentence in body.split_inclusive('。') {
                for (question, marker) in [(0, "限制甲"), (1, "数据乙"), (2, "反例丙")] {
                    if sentence.contains(marker) {
                        evidence.push(serde_json::json!({
                            "q":question,"chunk":id,"kind":"limitation",
                            "quote":sentence,"note":"与该维度相关"
                        }));
                    }
                }
            }
        }
        if self.fabricate {
            evidence.push(serde_json::json!({
                "q":0,"chunk":0,"kind":"fact",
                "quote":"这句话在任何片段里都不存在，是编造的。","note":"伪造"
            }));
        }
        let page_summaries = prompt
            .split("<chunk id=\"")
            .skip(1)
            .filter_map(|block| {
                block
                    .split_once("page_id=\"")?
                    .1
                    .split_once('\"')
                    .map(|(slug, _)| slug.to_string())
            })
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .map(|page| {
                serde_json::json!({
                    "page":page,
                    "summary":"本页围绕失败回滚、重试和批量反例提供了可核验材料。"
                })
            })
            .collect::<Vec<_>>();
        self.prompts.borrow_mut().push(prompt);
        Ok(AiReply::text(
            serde_json::json!({"evidence":evidence,"page_summaries":page_summaries}).to_string(),
        ))
    }

    fn input_headroom(
        &self,
        messages: &[ContextMessage],
        _: Option<&[ToolSpec]>,
    ) -> Result<Option<(usize, String)>> {
        Ok(self.max_prompt_chars.map(|limit| {
            let used = messages
                .iter()
                .map(|message| message.content.chars().count())
                .sum::<usize>();
            (limit.saturating_sub(used), "fixture".into())
        }))
    }
}

fn questions() -> Vec<String> {
    ["失败时怎么回滚", "重试次数的数据", "批量写入的反例"]
        .map(String::from)
        .to_vec()
}

fn run(
    store: &Store,
    provider: &Extractor,
    slugs: &[&str],
    budget: Option<(usize, &str)>,
) -> Result<serde_json::Value> {
    let conversation = store.create_conversation(Some("合成"), None)?;
    run_in(store, &conversation, provider, slugs, budget)
}

fn run_in(
    store: &Store,
    conversation: &str,
    provider: &Extractor,
    slugs: &[&str],
    budget: Option<(usize, &str)>,
) -> Result<serde_json::Value> {
    let result = synthesize(
        store,
        conversation,
        &Channel {
            provider,
            provider_name: "stub",
            result_budget: budget,
        },
        &Request {
            question: "写入失败、重试和批量写入分别有什么要求".into(),
            sub_questions: questions(),
            page_slugs: slugs.iter().map(|slug| slug.to_string()).collect(),
            queries: vec![],
        },
    )?;
    Ok(serde_json::from_str(&result)?)
}

#[test]
fn synthesis_reduces_verified_page_evidence_to_root_and_source_index() {
    let db = Db::new();
    let s = &db.store;
    // 标记分别落在第 0 块、第 0/1 块的重叠区、第 2 块；第 3 块没有任何词项命中。
    let body = manual(2000, &[(100, LIMIT), (610, COUNTER), (1500, DATA)]);
    let page = source(s, "https://example.com/synthesis-manual", &body);
    let provider = Extractor {
        fabricate: true,
        ..Default::default()
    };
    let value = run(s, &provider, &[&page.slug], None).unwrap();

    // 引文仍先在服务端逐字校验，但最终上下文只带根摘要和来源索引。
    let coverage = &value["coverage"];
    assert_eq!(provider.calls.get(), 3);
    assert_eq!(coverage["requests"], 3);
    assert_eq!(coverage["extract_requests"], 2);
    assert_eq!(coverage["reduce_requests"], 1);
    assert_eq!(coverage["pages_summarized"], 1);
    // 显式指定的页通读：四块都读了，没有未读范围。
    assert_eq!(coverage["chunks_total"], 4);
    assert_eq!(coverage["chunks_read"], 4);
    assert_eq!(coverage["unread"], serde_json::json!([]));
    assert_eq!(value["knowledge_reading"][&page.slug]["coverage"], "chunks");
    // 有证据的页进引用白名单，但不带摘录；原文没有进入结果。
    assert_eq!(
        value["knowledge_candidates"][0]["page_slug"],
        page.slug.as_str()
    );
    assert_eq!(value["knowledge_candidates"][0]["excerpt"], "");
    assert_eq!(
        value["knowledge_summary_tree"]["source_pages"][0]["page_slug"],
        page.slug
    );
    assert!(
        !value["knowledge_summary_tree"]["source_pages"][0]["content_hash"]
            .as_str()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        value["knowledge_summary_tree"]["summary"],
        "组级归纳：比较共同做法与适用条件。"
    );
    assert!(value["evidence"].is_null());
    assert!(!value.to_string().contains(FILLER));
    // 提取模型确实读到了原文片段。
    assert!(provider.prompts.borrow()[0].contains(FILLER));
}

#[test]
fn synthesis_reads_only_matching_chunks_of_retrieved_pages_and_reports_the_rest() {
    let db = Db::new();
    let s = &db.store;
    let body = manual(2000, &[(100, LIMIT), (610, COUNTER), (1500, DATA)]);
    let relevant = source(s, "https://example.com/synthesis-relevant", &body);
    let unrelated = source(
        s,
        "https://example.com/synthesis-unrelated",
        &"今天散步时看到的风景。".repeat(300),
    );
    let provider = Extractor::default();
    let value = run(s, &provider, &[], None).unwrap();
    // 没指定页面时按子问题检索；检索到的页只读有词项命中的块。
    let coverage = &value["coverage"];
    assert_eq!(coverage["chunks_read"], 3);
    assert_eq!(
        coverage["unread"],
        serde_json::json!([{"page_slug":relevant.slug,"unread_chunks":[3]}])
    );
    assert_eq!(value["coverage"]["pages_summarized"], 1);
    assert!(!value.to_string().contains(&unrelated.slug));
    assert!(!provider.prompts.borrow().concat().contains("散步"));
}

#[test]
fn synthesis_reduces_chunk_size_to_fit_provider_window() {
    let db = Db::new();
    let body = manual(2400, &[(100, LIMIT), (900, DATA), (1800, COUNTER)]);
    let page = source(
        &db.store,
        "https://example.com/synthesis-small-window",
        &body,
    );
    let provider = Extractor {
        max_prompt_chars: Some(6000),
        ..Default::default()
    };

    let value = run(&db.store, &provider, &[&page.slug], None).unwrap();
    assert!(value["coverage"]["chunks_total"].as_u64().unwrap() > 4);
    assert_eq!(
        value["coverage"]["chunks_read"],
        value["coverage"]["chunks_total"]
    );
    // Extraction prompts fit the small window; reduction prompts may contain
    // several bounded summaries and are validated by their own headroom checks.
    assert!(
        provider
            .prompts
            .borrow()
            .iter()
            .any(|prompt| prompt.contains("<chunk"))
    );
}

#[test]
fn synthesis_keeps_partial_results_and_only_caches_complete_runs() {
    let db = Db::new();
    let s = &db.store;
    let body = manual(2000, &[(100, LIMIT), (610, COUNTER), (1500, DATA)]);
    let page = source(s, "https://example.com/synthesis-partial", &body);

    // 第二批失败：第一批的证据照常返回，失败的范围记为未读。
    let flaky = Extractor {
        fail_on: 2,
        ..Default::default()
    };
    let conversation = s.create_conversation(Some("合成"), None).unwrap();
    let value = run_in(s, &conversation, &flaky, &[&page.slug], None).unwrap();
    assert_eq!(value["coverage"]["pages_summarized"], 1);
    assert_eq!(value["coverage"]["failed_batches"], 1);
    assert_eq!(
        value["coverage"]["unread"],
        serde_json::json!([{"page_slug":page.slug,"unread_chunks":[3]}])
    );
    // 不完整的提取不缓存：同样的调用会重新请求。
    let healthy = Extractor::default();
    let again = run_in(s, &conversation, &healthy, &[&page.slug], None).unwrap();
    assert_eq!(healthy.calls.get(), 0);
    assert_eq!(again["coverage"]["failed_batches"], 0);
    // 完整的提取在同一会话里复用（换渠道重跑不重复付费）。
    let idle = Extractor::default();
    let cached = run_in(s, &conversation, &idle, &[&page.slug], None).unwrap();
    assert_eq!(idle.calls.get(), 0);
    assert_eq!(
        cached["knowledge_summary_tree"],
        again["knowledge_summary_tree"]
    );
    let reopened = crate::storage::Store::open(&db.path).unwrap();
    let resumed_provider = Extractor::default();
    let resumed = run_in(
        &reopened,
        &conversation,
        &resumed_provider,
        &[&page.slug],
        None,
    )
    .unwrap();
    assert_eq!(
        resumed_provider.calls.get(),
        0,
        "完整 checkpoint 应跨进程复用"
    );
    assert_eq!(
        resumed["knowledge_summary_tree"],
        again["knowledge_summary_tree"]
    );

    // 第一次回复不是 JSON：带着错误重试一次。
    let other = s.create_conversation(Some("合成"), None).unwrap();
    let confused = Extractor {
        malformed_first: true,
        ..Default::default()
    };
    let repaired = run_in(s, &other, &confused, &[&page.slug], None).unwrap();
    assert_eq!(confused.calls.get(), 4);
    assert_eq!(repaired["coverage"]["pages_summarized"], 1);
    assert_eq!(repaired["coverage"]["failed_batches"], 0);
    // 修复重试也是一次模型请求，如实计数。
    assert_eq!(repaired["coverage"]["requests"], 4);

    // 每一批都失败：报错，而不是交回一份看似「没有相关证据」的空结果。
    let down = Extractor {
        fail_all: true,
        ..Default::default()
    };
    let error = run(s, &down, &[&page.slug], None).unwrap_err();
    assert!(error.to_string().contains("synthesis_extraction_failed"));
    assert_eq!(down.calls.get(), 2);

    // 运行被停止：立刻收手，不再发后面的批次。
    let halted = Extractor {
        stopped: true,
        ..Default::default()
    };
    assert!(run(s, &halted, &[&page.slug], None).is_err());
    assert_eq!(halted.calls.get(), 1);
}

#[test]
fn synthesis_fits_the_result_budget_and_skips_uncitable_pages() {
    let db = Db::new();
    let s = &db.store;
    // 80 条都与第一个子问题相关、文字各不相同的证据（整页只有一块）。
    let body: String = (0..600)
        .map(|index| {
            if index % 7 == 0 && index / 7 < 80 {
                format!("限制甲{:03}：要回滚。", index / 7)
            } else {
                FILLER.to_string()
            }
        })
        .collect();
    let page = source(s, "https://example.com/synthesis-budget", &body);
    let memo = s
        .create_wiki_page("memo", "私人记事", &"私人想法不外传。".repeat(200), &[])
        .unwrap();
    let cost = |value: &serde_json::Value| {
        crate::ai::budget::text_tokens(
            "fixture",
            &serde_json::Value::String(value.to_string()).to_string(),
        )
    };

    // 余量太小：一次子请求都不发。
    let provider = Extractor::default();
    let exhausted = run(s, &provider, &[&page.slug], Some((512, "fixture")));
    assert!(
        exhausted
            .unwrap_err()
            .to_string()
            .contains("synthesis_budget_exhausted")
    );
    assert_eq!(provider.calls.get(), 0);

    // Below the former arbitrary 4000-token gate, useful summaries still fit.
    let small = run(s, &provider, &[&page.slug], Some((3900, "fixture"))).unwrap();
    assert_eq!(small["coverage"]["pages_summarized"], 1);
    assert!(cost(&small) <= 3900);

    // 余量有限：输出只带压缩后的根摘要与来源索引，仍要受结果预算约束。
    let budget = 4500;
    let value = run(s, &provider, &[&page.slug], Some((budget, "fixture"))).unwrap();
    let kept = value["coverage"]["pages_summarized"].as_u64().unwrap() as usize;
    assert_eq!(kept, 1);
    assert!(value["evidence"].is_null());
    assert!(cost(&value) <= budget);

    // 不限预算时全部返回。
    let unlimited = Extractor::default();
    let all = run(s, &unlimited, &[&page.slug], None).unwrap();
    assert_eq!(all["coverage"]["pages_summarized"], 1);
    assert_eq!(all["coverage"]["pages_missing_summary"], 0);

    // 拿不到引用的页不读：记事本和不存在的页都列入 skipped，原文不送模型。
    let careful = Extractor::default();
    let value = run(s, &careful, &[&memo.slug, "missing/page", &page.slug], None).unwrap();
    assert_eq!(
        value["skipped"],
        serde_json::json!([
            {"page_slug":memo.slug,"reason":"not_citable"},
            {"page_slug":"missing/page","reason":"not_found"}
        ])
    );
    assert!(!careful.prompts.borrow().concat().contains("私人想法"));
    assert_eq!(value["coverage"]["pages_summarized"], 1);
}

#[test]
fn synthesis_compacts_duplicate_metadata_without_losing_summary_or_provenance() {
    let db = Db::new();
    let pages = (0..4)
        .map(|index| {
            source(
                &db.store,
                &format!("https://example.com/compact-synthesis-{index}"),
                &manual(700, &[(650, LIMIT)]),
            )
        })
        .collect::<Vec<_>>();
    let slugs = pages
        .iter()
        .map(|page| page.slug.as_str())
        .collect::<Vec<_>>();
    let provider = Extractor::default();
    let full = run(&db.store, &provider, &slugs, None).unwrap();
    let cost = |value: &serde_json::Value| {
        crate::ai::budget::text_tokens(
            "fixture",
            &serde_json::Value::String(value.to_string()).to_string(),
        )
    };
    let budget = cost(&full) - 100;
    assert!(budget >= 1024);
    let compact = run(&db.store, &provider, &slugs, Some((budget, "fixture"))).unwrap();
    assert!(cost(&compact) <= budget);
    assert_eq!(compact["coverage"]["result_compacted"], true);
    assert_eq!(compact["coverage"]["pages_summarized"], 4);
    assert_eq!(compact["coverage"]["unread"], serde_json::json!([]));
    assert_eq!(
        compact["knowledge_candidates"],
        full["knowledge_candidates"]
    );
    assert_eq!(
        compact["knowledge_summary_tree"]["summary"],
        full["knowledge_summary_tree"]["summary"]
    );
    let context = vec![ContextMessage::tool_result(
        "synthesis".into(),
        compact.to_string(),
    )];
    assert_eq!(crate::knowledge::candidates_in_context(&context).len(), 4);
}

#[test]
fn synthesis_shortens_delivered_root_but_keeps_full_read_coverage_and_citations() {
    let db = Db::new();
    let pages = (0..4)
        .map(|index| {
            source(
                &db.store,
                &format!("https://example.com/shortened-root-{index}"),
                &manual(700, &[(650, LIMIT)]),
            )
        })
        .collect::<Vec<_>>();
    let slugs = pages
        .iter()
        .map(|page| page.slug.as_str())
        .collect::<Vec<_>>();
    let provider = Extractor {
        root_summary: Some("先核对适用条件，再执行并检查结果；限制条件不能忽略。".repeat(80)),
        ..Default::default()
    };
    let full = run(&db.store, &provider, &slugs, None).unwrap();
    let cost = |value: &serde_json::Value| {
        crate::ai::budget::text_tokens(
            "fixture",
            &serde_json::Value::String(value.to_string()).to_string(),
        )
    };
    let budget = cost(&full) - 600;
    let compact = run(&db.store, &provider, &slugs, Some((budget, "fixture"))).unwrap();
    assert!(cost(&compact) <= budget);
    assert_eq!(compact["coverage"]["summary_shortened"], true);
    assert_eq!(compact["coverage"]["pages_read"], 4);
    assert_eq!(compact["coverage"]["unread"], serde_json::json!([]));
    assert_eq!(
        compact["knowledge_candidates"],
        full["knowledge_candidates"]
    );
    assert!(
        full["knowledge_summary_tree"]["summary"]
            .as_str()
            .unwrap()
            .starts_with(
                compact["knowledge_summary_tree"]["summary"]
                    .as_str()
                    .unwrap()
            )
    );
}

#[test]
fn synthesis_runs_group_and_root_reductions_for_multiple_pages() {
    let db = Db::new();
    let store = &db.store;
    let mut pages = Vec::new();
    for index in 0..5 {
        pages.push(source(
            store,
            &format!("https://example.com/synthesis-group-{index}"),
            &manual(700, &[(100, LIMIT), (150, DATA), (200, COUNTER)]),
        ));
    }
    let provider = Extractor::default();
    let slugs = pages
        .iter()
        .map(|page| page.slug.as_str())
        .collect::<Vec<_>>();
    let value = run(store, &provider, &slugs, None).unwrap();
    assert_eq!(
        value["knowledge_summary_tree"]["summary"],
        "根摘要：综合组间共识、差异和适用条件。"
    );
    assert_eq!(
        value["knowledge_summary_tree"]["source_pages"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    assert_eq!(value["coverage"]["reduce_requests"], 3);
    assert!(
        provider
            .prompts
            .borrow()
            .iter()
            .any(|prompt| prompt.contains("<root_groups>"))
    );
    assert!(!value.to_string().contains(FILLER));

    // 根节点请求失败时保留分组归并结果，明确标记降级，不丢失已完成页面。
    let root_down = Extractor {
        // 十页块分四次提取，然后两组归并，最后一次才是根请求。
        fail_on: 7,
        ..Default::default()
    };
    let conversation = store.create_conversation(Some("合成"), None).unwrap();
    let degraded = run_in(store, &conversation, &root_down, &slugs, None).unwrap();
    assert_eq!(degraded["coverage"]["root_failed"], true);
    assert_eq!(
        degraded["knowledge_summary_tree"]["source_pages"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    let root_retry = Extractor::default();
    let recovered = run_in(store, &conversation, &root_retry, &slugs, None).unwrap();
    assert_eq!(
        root_retry.calls.get(),
        1,
        "分组 checkpoint 应跳过已完成的组"
    );
    assert_eq!(recovered["coverage"]["root_failed"], false);
}

#[test]
fn synthesis_scales_to_twenty_pages_with_bounded_hierarchy() {
    let db = Db::new();
    let store = &db.store;
    let mut pages = Vec::new();
    for index in 0..20 {
        pages.push(source(
            store,
            &format!("https://example.com/synthesis-scale-{index}"),
            &manual(120, &[(10, LIMIT), (20, DATA), (30, COUNTER)]),
        ));
    }
    let provider = Extractor::default();
    let slugs = pages
        .iter()
        .map(|page| page.slug.as_str())
        .collect::<Vec<_>>();
    let value = run(store, &provider, &slugs, None).unwrap();
    assert_eq!(value["knowledge_summary_tree"]["level"], "root");
    assert_eq!(
        value["knowledge_summary_tree"]["source_pages"]
            .as_array()
            .unwrap()
            .len(),
        20
    );
    assert!(value["coverage"]["reduce_requests"].as_u64().unwrap() >= 7);
    assert!(value.to_string().len() < 20_000);
}

#[test]
#[ignore = "explicit real-provider acceptance; makes finite paid requests using synthetic pages"]
fn real_provider_summarizes_twenty_pages_and_invalidates_changed_page_version() {
    use crate::ai::provider::{OpenAiCompatibleConfig, OpenAiCompatibleProvider};
    use std::collections::HashMap;

    let text =
        std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".env"))
            .unwrap_or_default();
    let values: HashMap<_, _> = text
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim().trim_matches(['\'', '"'])))
        .collect();
    let config_value = |key: &str| {
        std::env::var(key)
            .ok()
            .or_else(|| values.get(key).map(|value| value.to_string()))
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| panic!("missing real-provider configuration {key}"))
    };
    let model = config_value("ELSEWHEN_AI_MODEL");
    let provider = OpenAiCompatibleProvider::new(OpenAiCompatibleConfig {
        base_url: config_value("ELSEWHEN_AI_BASE_URL"),
        api_key: config_value("ELSEWHEN_AI_API_KEY"),
        model: model.clone(),
        temperature: 0.1,
        max_tokens: None,
        context_window: None,
    })
    .unwrap();
    let db = Db::new();
    let store = &db.store;
    let mut pages = Vec::new();
    for index in 0..20 {
        let body = format!(
            "小红书运营增长资料第 {index} 页。选题要贴近目标读者的具体问题；标题清楚说明收益；封面突出一个重点；正文给出可执行步骤。发布后观察点击、收藏和关注转化，按数据调整下一篇。不同账号的受众、更新频率和内容形式需要分别验证。{}",
            "不要只看短期播放量，应比较收藏率、关注率和后续互动。".repeat(24)
        );
        pages.push(source(
            store,
            &format!("https://example.com/live-synthesis/{index}"),
            &body,
        ));
    }
    let conversation = store
        .create_conversation(Some("real synthesis acceptance"), None)
        .unwrap();
    let request = Request {
        question: "综合这些资料，如何运营小红书并稳定提升涨粉效果？".into(),
        sub_questions: vec![
            "选题、标题和封面有哪些可复用做法？".into(),
            "发布后应观察哪些数据并如何复盘？".into(),
            "方法适用条件和常见误区是什么？".into(),
        ],
        page_slugs: pages.iter().map(|page| page.slug.clone()).collect(),
        queries: vec![],
    };
    let channel = Channel {
        provider: &provider,
        provider_name: "real-provider-acceptance",
        result_budget: Some((20_000, &model)),
    };
    let started = std::time::Instant::now();
    let first: serde_json::Value =
        serde_json::from_str(&synthesize(store, &conversation, &channel, &request).unwrap())
            .unwrap();
    assert_eq!(first["coverage"]["pages_read"], 20);
    assert_eq!(first["coverage"]["pages_summarized"], 20);
    assert_eq!(
        first["knowledge_summary_tree"]["source_pages"]
            .as_array()
            .unwrap()
            .len(),
        20
    );
    assert!(
        first["knowledge_summary_tree"]["summary"]
            .as_str()
            .is_some_and(|summary| !summary.trim().is_empty())
    );
    assert!(first.to_string().len() < 20_000);

    let changed_page = &pages[7];
    let old_hash = first["knowledge_summary_tree"]["source_pages"][7]["content_hash"]
        .as_str()
        .unwrap()
        .to_string();
    store.connection.execute(
        "UPDATE wiki_pages SET content_md=content_md || char(10) || '补充条件：需按账号人群重新验证。' WHERE slug=?1",
        [&changed_page.slug],
    ).unwrap();
    let second: serde_json::Value =
        serde_json::from_str(&synthesize(store, &conversation, &channel, &request).unwrap())
            .unwrap();
    let new_hash = second["knowledge_summary_tree"]["source_pages"][7]["content_hash"]
        .as_str()
        .unwrap();
    assert_ne!(new_hash, old_hash, "改页后来源索引必须绑定新版本");
    let refreshed: i64 = store.connection.query_row(
        "SELECT COUNT(*) FROM knowledge_synthesis_checkpoints WHERE node_key=?1 AND content_hash=?2 AND node_type='leaf' AND status='complete'",
        rusqlite::params![changed_page.slug, new_hash],
        |row| row.get(0),
    ).unwrap();
    assert_eq!(refreshed, 1, "改页后应生成绑定新 hash 的叶子摘要");
    eprintln!(
        "real synthesis acceptance: pages=20, elapsed_ms={}, requests_first={}, requests_second={}",
        started.elapsed().as_millis(),
        first["coverage"]["requests"],
        second["coverage"]["requests"]
    );
}

#[test]
fn synthesis_tool_needs_a_provider_and_its_pages_are_citable_in_the_text_protocol() {
    use crate::ai::tool::{ToolCall, ToolRegistry, ToolRuntime, dispatch, dispatch_with_knowledge};
    let db = Db::new();
    let s = &db.store;
    let page = source(
        s,
        "https://example.com/synthesis-tool",
        &manual(700, &[(100, LIMIT)]),
    );
    let conversation = s.create_conversation(Some("合成"), None).unwrap();
    let call = ToolCall::new(
        "synthesize_knowledge",
        serde_json::json!({
            "question":"写入失败有什么要求","sub_questions":["失败时怎么回滚"],
            "page_slugs":[page.slug]
        }),
    );
    // 只读、常驻：分发时不开写事务（子请求期间不占写锁），也不需要先启用。
    let registry = ToolRegistry::default();
    let tool = registry.get("synthesize_knowledge").unwrap();
    assert_eq!(tool.policy(), crate::ai::tool::ToolPolicy::Read);
    assert!(!tool.deferred());
    // 没有 provider 的场景（确认后执行、内部调用）明确报错。
    let missing = dispatch(&call, &registry, s, &conversation);
    assert!(!missing.success);
    assert!(missing.content.contains("synthesis_provider_unavailable"));

    let provider = Extractor::default();
    let result = dispatch_with_knowledge(
        &call,
        &ToolRegistry::default(),
        s,
        &conversation,
        &[],
        ToolRuntime {
            provider: Some((&provider, "stub")),
            result_budget: None,
        },
    );
    assert!(result.success, "{}", result.content);
    // 两种协议下，留下证据的页都能被后续回答引用。
    for message in [
        ContextMessage::tool_result("call-1".into(), result.content.clone()),
        ContextMessage::new(
            "system",
            format!("工具「synthesize_knowledge」执行结果：{}", result.content),
        ),
        ContextMessage::new(
            "system",
            format!(
                "Result of tool \"synthesize_knowledge\": {}",
                result.content
            ),
        ),
    ] {
        let candidates = candidates_in_context(&[message]);
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].page_slug, page.slug);
    }
}
