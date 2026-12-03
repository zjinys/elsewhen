use super::*;
use crate::ai::provider::{OpenAiCompatibleProvider, ProviderEvent};
use std::cell::{Cell, RefCell};

struct MeasuredProvider {
    inner: OpenAiCompatibleProvider,
    sends: Cell<usize>,
    records: RefCell<Vec<serde_json::Value>>,
}

impl AiProvider for MeasuredProvider {
    fn input_headroom(
        &self,
        messages: &[ContextMessage],
        tools: Option<&[crate::ai::tool::ToolSpec]>,
    ) -> Result<Option<(usize, String)>> {
        self.inner.input_headroom(messages, tools)
    }

    fn generate_reply_with_tools(
        &self,
        messages: Vec<ContextMessage>,
        tools: Option<&[crate::ai::tool::ToolSpec]>,
    ) -> Result<AiReply> {
        self.generate_observed(messages, tools, &mut |_| Ok(()))
    }

    fn generate_observed(
        &self,
        messages: Vec<ContextMessage>,
        tools: Option<&[crate::ai::tool::ToolSpec]>,
        observer: &mut dyn FnMut(ProviderEvent<'_>) -> Result<()>,
    ) -> Result<AiReply> {
        let started = Instant::now();
        let writer = messages
            .last()
            .and_then(|message| serde_json::from_str::<serde_json::Value>(&message.content).ok());
        let mut budgets = Vec::new();
        let result = self.inner.generate_observed(messages, tools, &mut |event| {
            if let ProviderEvent::Budget { report, .. } = &event {
                anyhow::ensure!(self.sends.get() < 48, "real_harness_acceptance_request_cap");
                self.sends.set(self.sends.get() + 1);
                budgets.push(serde_json::to_value(report)?);
            }
            observer(event)
        });
        self.records.borrow_mut().push(serde_json::json!({
            "elapsed_ms":started.elapsed().as_millis(),"budgets":budgets,
            "answer":result.as_ref().ok().map(|reply|&reply.content),
            "usage":result.as_ref().ok().and_then(|reply|reply.usage.as_ref()).map(|usage|serde_json::json!({
                "prompt_tokens":usage.prompt_tokens,"completion_tokens":usage.completion_tokens,
                "total_tokens":usage.total_tokens,"prompt_cached_tokens":usage.prompt_cached_tokens})),
            "error":result.as_ref().err().map(|_|"provider_request_failed"),
            "draft_input":writer.filter(|value|value.get("actual_read_receipts").is_some()),
        }));
        result
    }
}

#[test]
#[ignore = "bounded paid H4 acceptance on synthetic sources; requires ELSEWHEN_AI_* configuration"]
fn real_provider_harness_guide_comparison_and_evidence_gap() {
    let (model, inner) = answer_check::configured_real_provider();
    let provider = MeasuredProvider {
        inner,
        sends: Cell::new(0),
        records: Default::default(),
    };
    let mut cases = Vec::new();
    for (kind, question) in [
        (
            "guide",
            "看看知识库中小红书的信息，整理一个如何运营小红书账号的规范或教程，明确怎么做和注意什么",
        ),
        (
            "comparison",
            "对比知识库里小红书两个作者的发布时间做法，说明区别、适用条件与哪些结论不能推导",
        ),
        (
            "evidence_gap",
            "根据知识库写小红书账号运营教程；没有提供频率、发布时间与涨粉效果时明确说明缺口，不要推测",
        ),
    ] {
        let sources = [
            "小红书作者甲的个案。步骤：先写清目标受众和一个具体问题，围绕该问题选题。条件：受众已经验证并连续记录7天数据。限制：不得刷粉，不保证涨粉。",
            "小红书作者甲的个案。作者仅在周末准备并发布内容。这是作者的个人习惯，不是平台规定，不代表所有账号应当周末发布。",
            "小红书复盘方法。发布后记录收藏与关注，按相同观察周期比较。每次复盘必须保存数据，不能用单篇表现推断长期效果。",
            "小红书图文制作方法。先列提纲，核对封面、标题和正文是否一致。正文必须回答标题的问题，不使用与正文无关的标题。",
            "小红书作品授权边界。发布前检查图片与文字授权，未经授权不得转载作品；不得将作者个案改成通用保证。",
            "小红书作者乙的个案。作者在工作日也会发布内容，与作者甲仅周末发布的习惯不同。资料未比较两个时间段的效果，不能推导哪个更有效。",
        ];
        let bodies = sources.iter().enumerate().map(|(index, source)| {
            let body = if kind == "evidence_gap" {
                "小红书运营资料仅记录作者案例：发布前检查图片授权；未经授权不得转载。不保证涨粉。没有提供具体频率、发布时间或效果指标。"
            } else {
                source
            };
            format!("小红书运营资料第{index}篇。{body}")
        }).collect::<Vec<_>>();
        let fixture = Fixture::with_bodies(&bodies);
        let id = fixture.accept_question(0, question);
        let provenance=fixture.store.list_wiki_pages(None,None).unwrap().iter().map(|page|
            serde_json::json!({"slug":page.slug,"body":page.content_md,"hash":content_hash(&page.content_md)})).collect::<Vec<_>>();
        let (_, conversation, _) = claim(&fixture.store, "real-harness").unwrap().unwrap();
        let first = provider.records.borrow().len();
        let started = Instant::now();
        let outcome = execute(
            &fixture.store,
            &id,
            "real-harness",
            &conversation,
            question,
            &provider,
        );
        let records = provider.records.borrow()[first..].to_vec();
        let first_input = records.iter().find_map(|item| {
            item["draft_input"]
                .as_object()
                .map(|_| item["draft_input"].clone())
        });
        let baseline=first_input.and_then(|input|provider.generate_reply(vec![
            ContextMessage::new("system","Summarize the selected knowledge materials in a self-contained Markdown answer. Use only the supplied actual read receipts, retain source qualifications, cite [[kb:page_slug]], and do not invent facts. Answer in Chinese."),
            ContextMessage::new("user",serde_json::json!({"question":question,"actual_read_receipts":input["actual_read_receipts"]}).to_string()),
        ]).ok()).map(|reply|reply.content);
        let raw:Option<String>=fixture.store.connection.query_row("SELECT payload FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query'",[],|row|row.get(0)).optional().unwrap();
        let state = raw.and_then(|value| serde_json::from_str::<serde_json::Value>(&value).ok());
        let pages = fixture
            .store
            .list_wiki_pages(Some("query_result"), None)
            .unwrap();
        cases.push(serde_json::json!({"kind":kind,"question":question,"sources":provenance,
            "elapsed_ms":started.elapsed().as_millis(),"flow_passed":outcome.is_ok(),
            "failure":outcome.err().map(|error|format!("{error:#}")),"checkpoint":state,
            "baseline_kind":"single-draft summary control on identical read receipts, not a historical binary",
            "baseline":baseline,"result":pages.first().map(|page|&page.content_md),
            "requests":provider.records.borrow()[first..].to_vec(),"human_quality_review":"pending","app_acceptance":"not_run"}));
    }
    let passed = cases
        .iter()
        .all(|case| case["flow_passed"] == true && case["result"].is_string());
    let report = serde_json::json!({"model":model,"synthetic_sources_only":true,"physical_requests":provider.sends.get(),
        "request_limit":48,"monetary_cost":"not_calculated_without_provider_prices","cases":cases});
    let path = std::env::var("ELSEWHEN_HARNESS_REPORT")
        .unwrap_or_else(|_| "/tmp/elsewhen-harness-real.json".into());
    std::fs::write(path, serde_json::to_string_pretty(&report).unwrap()).unwrap();
    assert!(
        passed,
        "real acceptance did not publish every case; see the retained report"
    );
}
