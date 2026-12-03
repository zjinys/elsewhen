//! read_tools.rs：原 tool/mod.rs 同名分段外移，行为零变化。

use super::Tool;
use super::ToolContext;
use super::dispatch::{arg_i64, arg_str, arg_str_opt};
use anyhow::{Context, Result};
use serde_json::{Value, json};

// ── 只读工具 ────────────────────────────────────────────────────

/// 列出个人规则库中的全部规则
pub(super) struct ListRulesTool;
impl Tool for ListRulesTool {
    fn name(&self) -> &'static str {
        "list_rules"
    }
    fn description(&self) -> &'static str {
        "分页读取生效规则。每次返回一条规则的原文或片段；next_cursor 非空时将其原样传入 cursor 续读。"
    }
    fn parameters_schema(&self) -> Value {
        json!({"type":"object","properties":{"cursor":{"type":"string"}},"additionalProperties":false})
    }
    fn minimum_result_tokens(&self) -> usize {
        512
    }
    fn run(&self, args: &Value, ctx: &ToolContext) -> Result<String> {
        let entries = ctx
            .store
            .list_active_rules()?
            .into_iter()
            .map(|rule| (rule.id, rule.content))
            .collect();
        list_fragment("active_rules", "active", entries, args, ctx)
    }
}

/// Return a version-bound character range of one entry within the serialized result budget.
pub(super) fn list_fragment(
    field: &str,
    scope: &str,
    mut entries: Vec<(String, String)>,
    args: &Value,
    ctx: &ToolContext,
) -> Result<String> {
    use crate::storage::knowledge::content_hash;
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let versions: Vec<_> = entries
        .iter()
        .map(|(id, text)| (id, content_hash(text)))
        .collect();
    let snapshot = content_hash(&serde_json::to_string(&(field, scope, &versions))?);
    let (index, start) = match args.get("cursor") {
        None => (0, 0),
        Some(cursor) => {
            let (version, index, start): (String, usize, usize) =
                serde_json::from_str(cursor.as_str().context("invalid list cursor")?)
                    .context("invalid list cursor")?;
            anyhow::ensure!(
                version == snapshot,
                "stale cursor: list changed; restart without cursor"
            );
            anyhow::ensure!(index < entries.len(), "invalid list cursor index");
            (index, start)
        }
    };
    let Some((id, text)) = entries.get(index) else {
        return Ok(json!({(field):[],"entry_count":0,"next_cursor":null}).to_string());
    };
    let total = text.chars().count();
    anyhow::ensure!(
        start < total || (total == 0 && start == 0),
        "invalid list cursor offset"
    );
    let (budget, model) = ctx.runtime.result_budget.unwrap_or((1260, "unknown"));
    let mut count = (total - start).min(budget.saturating_mul(4).max(1));
    loop {
        let end = start + count;
        let next = if end < total {
            Some((index, end))
        } else if index + 1 < entries.len() {
            Some((index + 1, 0))
        } else {
            None
        };
        let cursor = next.map(|(i, pos)| json!([snapshot, i, pos]).to_string());
        let content: String = text.chars().skip(start).take(count).collect();
        let out = json!({(field):[{"id":id,"body_hash":versions[index].1,
                "start":start,"end":end,"total":total,"content":content}],"entry_count":entries.len(),"next_cursor":cursor})
        .to_string();
        if crate::ai::budget::text_tokens(model, &json!(out).to_string()) <= budget {
            return Ok(out);
        }
        anyhow::ensure!(count > 1, "list fragment cannot fit result budget");
        count /= 2;
    }
}

/// 列出知识库页面
pub(super) struct ListWikiPagesTool;
impl Tool for ListWikiPagesTool {
    fn name(&self) -> &'static str {
        "list_wiki_pages"
    }
    fn description(&self) -> &'static str {
        "分页列出知识库页面，按最近更新排序，返回标题、slug 与限长摘要。默认 10 条，最多 20 条；按 next_offset 继续。查找特定主题优先 search_knowledge_base，阅读正文用 get_wiki_page。"
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type":"object",
            "properties":{
                "kind":{"type":"string","description":"页面类型，可选。已知类型：topic/source/insight/principle/method/case/relationship/decision/habit/project/asset/constraint"},
                "limit":{"type":"integer","minimum":1,"maximum":20,"description":"本批条数，默认 10，最多 20"},
                "offset":{"type":"integer","minimum":0,"description":"跳过的匹配页面数，默认 0；续读用返回的 next_offset"},
                "cursor":{"type":"string","description":"版本化续读位置，原样传入返回的 cursor"}
            },
            "additionalProperties":false
        })
    }
    fn run(&self, args: &Value, ctx: &ToolContext) -> Result<String> {
        let kind = arg_str_opt(args, "kind");
        let limit = arg_i64(args, "limit", 10).clamp(1, 20);
        let cursor: Option<(i64, Option<String>, i64)> = args
            .get("cursor")
            .map(|v| {
                serde_json::from_str(v.as_str().context("invalid wiki directory cursor")?)
                    .map_err(anyhow::Error::from)
            })
            .transpose()?;
        let offset = cursor
            .as_ref()
            .map_or_else(|| arg_i64(args, "offset", 0).max(0), |v| v.2);
        let (version, total, pages) =
            ctx.store
                .list_wiki_directory(kind.as_deref(), limit, offset)?;
        if let Some((expected, filter, _)) = cursor {
            anyhow::ensure!(
                expected == version && filter == kind && offset >= 0,
                "stale wiki directory cursor"
            );
        }
        let render = |count: usize| {
            if total == 0 {
                return "知识库暂无页面".to_string();
            }
            let next_offset = offset.saturating_add(count as i64);
            let mut out = format!(
                "知识库共 {total} 页匹配，本批 {} 页（offset={offset}）：\n",
                count
            );
            for p in pages.iter().take(count) {
                let status = if p.status == "active" {
                    ""
                } else {
                    "（非 active）"
                };
                out.push_str(&format!(
                    "- {}（{}，slug: {}）{status}：{}\n",
                    directory_excerpt(&p.title, 100),
                    p.kind,
                    p.slug,
                    directory_excerpt(&p.summary, 80)
                ));
            }
            if next_offset < total && next_offset > offset {
                let cursor = json!([version, kind, next_offset]);
                out.push_str(&format!("目录尚未列完；继续调用 list_wiki_pages，保持 kind 过滤，传入 cursor={cursor} 和 limit={limit}（next_offset={next_offset}）。\n"));
            } else {
                out.push_str("目录已到末尾。\n");
            }
            out.push_str("以上仅为目录摘要截选，不是页面全文；按主题查找请用 search_knowledge_base，读取全文片段请用 get_wiki_page。\n");
            // 预防：模型常拿本列表的 slug 直接当 save_knowledge_draft 的来源，
            // 被证据校验拒绝后又圆谎说已保存。在此提前声明限制。
            out.push_str(
                "（注意：以上 slug 仅供查看页面用；要作为 save_knowledge_draft 的 source_slugs，\n\
             必须先 search_knowledge_base 或 get_wiki_page 把该页提供给当前对话。）",
            );
            out
        };
        let mut count = pages.len();
        loop {
            let out = render(count);
            let fits = ctx.runtime.result_budget.is_none_or(|(tokens, model)| {
                crate::ai::budget::text_tokens(model, &Value::String(out.clone()).to_string())
                    <= tokens
            });
            if fits {
                return Ok(out);
            }
            if count <= 1 {
                let receipt = format!(
                    "Directory omitted: result budget. No pages read. offset={offset}, total={total}"
                );
                anyhow::ensure!(
                    ctx.runtime.result_budget.is_none_or(|(tokens, model)| {
                        crate::ai::budget::text_tokens(
                            model,
                            &Value::String(receipt.clone()).to_string(),
                        ) <= tokens
                    }),
                    "wiki_directory_result_budget_insufficient"
                );
                return Ok(receipt);
            }
            count -= 1;
        }
    }
}

fn directory_excerpt(text: &str, limit: usize) -> String {
    let mut chars = text.chars();
    let excerpt: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        format!("{excerpt}…[截选]")
    } else {
        excerpt
    }
}

/// 获取单个知识库页面全文
pub(super) struct GetWikiPageTool;
impl Tool for GetWikiPageTool {
    fn name(&self) -> &'static str {
        "get_wiki_page"
    }
    fn description(&self) -> &'static str {
        "按已知 slug 读取知识页，返回全文或可继续读取的片段及来源状态。摘要不足以核对具体要求；长文按 next_offset 继续，携带 content_hash 核对版本。"
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type":"object",
            "properties":{
                "slug":{"type":"string","description":"页面 slug，必填"},
                "offset":{"type":"integer","minimum":0,"description":"正文字符偏移，默认0；继续读取用返回的next_offset"},
                "content_hash":{"type":"string","description":"继续读取时必填，使用前一片段的content_hash，防止拼接不同版本"}
            },
            "required":["slug"],
            "additionalProperties":false
        })
    }
    fn run(&self, args: &Value, ctx: &ToolContext) -> Result<String> {
        let slug = arg_str(args, "slug")?;
        let page = ctx
            .store
            .get_wiki_page(&slug)?
            .context("没有找到该知识页")?;
        for event in &page.source_event_ids {
            anyhow::ensure!(
                ctx.store.memory_event_visible(event)?,
                "wiki_source_outside_request_snapshot"
            );
        }
        let offset = match args.get("offset") {
            None => 0,
            Some(value) => value
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .context("wiki_read_offset_invalid")?,
        };
        let hash = crate::storage::knowledge::content_hash(&page.content_md);
        if offset > 0 || args.get("content_hash").is_some() {
            anyhow::ensure!(
                args.get("content_hash").and_then(Value::as_str) == Some(hash.as_str()),
                format!(
                    "wiki_read_version_changed: 页面版本已更新；请从 offset=0 重新读取，当前 content_hash={hash}"
                )
            );
        }
        let total = page.content_md.chars().count();
        anyhow::ensure!(offset <= total, "wiki_read_offset_invalid");
        // 单次至多 8000 字符：输出预留与窗口已按模型族放大，5 万字手册
        // 从 20+ 次翻页降到 ~7 次；翻页轮次烧尽是合成型问题的主要
        // 失败模式（run 564fe4bb/8fd94ade）。
        const MAX_READ_CHARS: usize = 8000;
        // 余量连这么多都放不下时不再返回碎片（读得完的页尾除外）。
        // 多页总结时每个调用共享同一轮余量；最低片段不能过大，否则
        // 最后一个页面会被错误地判成整轮预算失败。短片段仍带完整
        // reading 元数据，模型可以在下一轮继续读取。
        const MIN_READ_CHARS: usize = 256;
        let available: Vec<char> = page
            .content_md
            .chars()
            .skip(offset)
            .take(MAX_READ_CHARS)
            .collect();
        let citation = crate::knowledge::citation_for_page_explicit(
            ctx.store,
            &page,
            "用户明确打开此页".into(),
            0,
        )?;
        let render = |length: usize| -> String {
            let excerpt: String = available[..length].iter().collect();
            let end = offset + length;
            let reading = json!({
                "coverage":if offset == 0 && end == total { "full" } else { "excerpt" },
                "start_char":offset,"end_char":end,"total_chars":total,
                "next_offset":if end < total { Some(end) } else { None },"content_hash":hash
            });
            match &citation {
                Some(citation) => {
                    let mut citation = citation.clone();
                    citation.excerpt = excerpt;
                    json!({"knowledge_candidates":[citation],"knowledge_reading":{(slug.clone()):reading}})
                        .to_string()
                }
                None => json!({"knowledge_candidates":[],"unverified_page":{
                    "slug":page.slug,"title":page.title,
                    "content_md":excerpt,"reading":reading,
                    "notice":"仅供读取与编辑；缺少有效来源、来源待复核或已被拒绝，不可作为正面证据。"
                }})
                .to_string(),
            }
        };
        // 预算前移：代理循环量出了下一次请求还能容纳多少，这里按余量决定
        // 返回多长，而不是返回 8000 字符之后再被预算层截断。结果会作为
        // JSON 字符串嵌进请求，所以按嵌入后的形态计数。
        let fits = |length: usize| match ctx.runtime.result_budget {
            None => true,
            Some((tokens, model)) => {
                crate::ai::budget::text_tokens(model, &Value::String(render(length)).to_string())
                    <= tokens
            }
        };
        let mut length = available.len();
        if !fits(length) {
            let (mut low, mut high) = (0, length);
            while low + 1 < high {
                let middle = (low + high) / 2;
                if fits(middle) {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            length = low;
            if length < MIN_READ_CHARS.min(available.len()) {
                length = MIN_READ_CHARS.min(available.len());
                if !fits(length) {
                    // 预算只够传递游标时也返回成功的 reading 元数据，
                    // 让 agent 能继续处理其他页面，而不是把整个任务打成失败。
                    length = 0;
                }
            }
        }
        let access = uuid::Uuid::new_v4().to_string();
        ctx.store
            .memory_page_access(&slug, ctx.conversation_id, &access, "opened")?;
        Ok(render(length))
    }
}

/// 每日 token 用量统计
pub(super) struct DailyTokenUsageTool;
impl Tool for DailyTokenUsageTool {
    fn name(&self) -> &'static str {
        "get_daily_token_usage"
    }
    fn description(&self) -> &'static str {
        "查询最近 N 天每天调 AI 的 token 用量统计。"
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type":"object",
            "properties":{"days":{"type":"integer","description":"查询天数，默认 7"}},
            "additionalProperties":false
        })
    }
    fn run(&self, args: &Value, ctx: &ToolContext) -> Result<String> {
        let days = arg_i64(args, "days", 7).clamp(1, 90);
        let daily = ctx.store.daily_token_usage(days as u32)?;
        if daily.is_empty() {
            return Ok("该时间段没有 AI 调用记录".to_string());
        }
        let mut out = String::from("每日 token 用量：\n");
        for d in daily {
            out.push_str(&format!(
                "- {}：{} tokens（{} 次调用）\n",
                d.date, d.total_tokens, d.call_count
            ));
        }
        Ok(out)
    }
}

/// 知识库全文搜索
pub(super) struct SearchKnowledgeBaseTool;
impl Tool for SearchKnowledgeBaseTool {
    fn name(&self) -> &'static str {
        "search_knowledge_base"
    }
    fn description(&self) -> &'static str {
        "在知识库页面、个人事件记录与当前会话历史讨论中按关键词搜索，返回相关片段；跨会话讨论请用 search_conversations 和 read_conversation_turns。按 history_instructions 核对范围、来源角色与有效性（知识页带 slug，用户记录带日期和原文片段；不要展示 event_id、snapshot_id 等内部 ID）。\
         涉及用户过往细节或约定时先检索，闲聊不必检索。"
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type":"object",
            "properties":{
                "query":{"type":"string","description":"搜索关键词，必填"},
                "cursor":{"type":"string","description":"Pass next_cursor to continue the ranked page matches."},
                "alternate_queries":{"type":"array","maxItems":3,"items":{"type":"string"},"description":"可选的最多3种同义／概念改写或跨语言关键词，保持同一问题，扩大召回后核对适用条件"},
                "limit":{"type":"integer","description":"最多返回条数，默认 5"}
            },
            "required":["query"],
            "additionalProperties":false
        })
    }
    fn run(&self, args: &Value, ctx: &ToolContext) -> Result<String> {
        let query = arg_str(args, "query")?;
        let limit = arg_i64(args, "limit", 5).clamp(1, 20) as usize;
        let mut queries = vec![query.clone()];
        if let Some(alternates) = args.get("alternate_queries") {
            let alternates: Vec<String> = serde_json::from_value(alternates.clone())?;
            anyhow::ensure!(alternates.len() <= 3, "knowledge_query_limit");
            queries.extend(alternates);
        }
        let ranked =
            crate::knowledge::select::select_knowledge_variants(ctx.store, &queries, 12000)?;
        let version = crate::storage::knowledge::content_hash(
            &json!([
                queries,
                ranked
                    .iter()
                    .map(|hit| (
                        &hit.citation.page_slug,
                        &hit.citation.content_hash,
                        &hit.generated_summary,
                        hit.hit_offset
                    ))
                    .collect::<Vec<_>>()
            ])
            .to_string(),
        );
        let offset = match args.get("cursor") {
            None => 0,
            Some(raw) => {
                let (basis, offset): (String, usize) =
                    serde_json::from_str(raw.as_str().context("invalid search cursor")?)?;
                anyhow::ensure!(
                    basis == version && offset < ranked.len(),
                    "stale search cursor"
                );
                offset
            }
        };
        let total = ranked.len();
        let hits: Vec<_> = ranked.into_iter().skip(offset).take(limit).collect();
        let warnings = crate::knowledge::negative::select_warnings(ctx.store, &queries, 1600)?;
        let events = crate::knowledge::recall::event_excerpts(ctx.store, &queries, limit, None)?;
        // 命中页的篇幅超过本轮读得完的量时给一个确定性的指路（只看结果数据，
        // 不看用户文本）；要不要综合仍由模型判断。
        let heavy = hits.iter().any(|hit| hit.total_chars > 8000)
            || hits.iter().map(|hit| hit.total_chars).sum::<usize>() > 24_000;
        let mut reading = serde_json::Map::new();
        let mut candidates = Vec::with_capacity(hits.len());
        for hit in hits {
            let mut entry = json!({
                "coverage":if hit.hit_offset.is_none() { "full" } else { "excerpt" },
                "total_chars":hit.total_chars
            });
            if let Some(offset) = hit.hit_offset {
                // 命中片段在页内的起点：get_wiki_page 可带 content_hash 直接
                // 从这里读，不必从头翻页。
                entry["hit_offset"] = offset.into();
            }
            if let Some(summary) = hit.generated_summary {
                // 生成摘要与原文摘录分开放：excerpt 仍是逐字原文，摘要明示
                // 种类，不能被当作引文或具体要求的依据。
                entry["generated_summary"] = summary.into();
            }
            reading.insert(hit.citation.page_slug.clone(), entry);
            candidates.push(hit.citation);
        }
        let history =
            crate::ai::memory::history::search(ctx.store, ctx.conversation_id, &queries, &[])
                .ok()
                .flatten();
        let history_instructions = if history.is_some() {
            ctx.store
                .render_context_instruction("history_recall", &[])
                .ok()
        } else {
            None
        };
        let mut result = json!({"knowledge_candidates":candidates,"knowledge_reading":reading,"knowledge_warnings":warnings,"events":events,"conversation_history":history,"history_instructions":history_instructions});
        let continuation = |returned: usize| {
            (offset + returned < total).then(|| json!([version, offset + returned]).to_string())
        };
        result["candidate_start"] = offset.into();
        result["candidate_count"] = total.into();
        result["next_cursor"] = json!(continuation(
            result["knowledge_candidates"]
                .as_array()
                .map_or(0, Vec::len)
        ));
        if heavy {
            result["suggest"] = "synthesize_knowledge".into();
        }
        if let Some((tokens, model)) = ctx.runtime.result_budget {
            while crate::ai::budget::text_tokens(
                model,
                &Value::String(result.to_string()).to_string(),
            ) > tokens
            {
                if !result["conversation_history"].is_null() {
                    result["conversation_history"] = Value::Null;
                    result["history_omitted_by_budget"] = true.into();
                } else if !result["history_instructions"].is_null() {
                    result["history_instructions"] = Value::Null;
                } else {
                    // Remove complete records, never truncate serialized JSON. Keep
                    // reading metadata paired with the candidates that survive.
                    let mut removed = false;
                    for key in ["events", "knowledge_warnings", "knowledge_candidates"] {
                        if key == "knowledge_candidates"
                            && result[key].as_array().is_some_and(|a| a.len() == 1)
                        {
                            let item = &mut result[key][0];
                            let text = item["excerpt"].as_str().unwrap_or("");
                            if text.chars().count() > 1 {
                                let shorter =
                                    crate::knowledge::shorten(text, text.chars().count() / 2);
                                let slug =
                                    item["page_slug"].as_str().unwrap_or_default().to_owned();
                                item["excerpt"] = shorter.into();
                                result["knowledge_reading"][&slug]["coverage"] = "excerpt".into();
                                result["omitted_by_budget"] = true.into();
                                removed = true;
                                break;
                            }
                        }
                        if let Some(item) = result[key].as_array_mut().and_then(|items| items.pop())
                        {
                            if key == "knowledge_candidates" {
                                result["next_cursor"] = json!(continuation(
                                    result["knowledge_candidates"]
                                        .as_array()
                                        .map_or(0, Vec::len)
                                ));
                                if let Some(slug) = item["page_slug"].as_str() {
                                    if let Some(reading) =
                                        result["knowledge_reading"].as_object_mut()
                                    {
                                        reading.remove(slug);
                                    }
                                }
                            }
                            removed = true;
                            result["omitted_by_budget"] = true.into();
                            break;
                        }
                    }
                    anyhow::ensure!(removed, "knowledge_result_budget_insufficient");
                }
            }
        }
        Ok(result.to_string())
    }
}

/// 跨页综合 / 通读长页：工具内部分批阅读原文，只返回校验过的逐字证据。
pub(super) struct SynthesizeKnowledgeTool;
impl Tool for SynthesizeKnowledgeTool {
    fn minimum_result_tokens(&self) -> usize {
        crate::knowledge::synthesis::MIN_RESULT_TOKENS
    }
    fn name(&self) -> &'static str {
        "synthesize_knowledge"
    }
    fn description(&self) -> &'static str {
        "跨多篇知识页比较或归纳：默认复用通用页摘要，缺失或过期时先生成并保存，再返回摘要与版本化来源。reading_mode=verify/full 时先补摘要再核对原文。子请求有界并记账；具体原句可用 get_wiki_page 按范围补读。"
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type":"object",
            "properties":{
                "question":{"type":"string","description":"要回答的问题，完整复述，必填"},
                "reading_mode":{"type":"string","enum":["summary","verify","full"],"description":"默认 summary：摘要优先。verify：以 sub_questions 明确具体缺口，每项按相关度定位最多四个来源，每来源最多三个原文窗口、各最多 1200 字符，超额来源和后续命中明确标未读取；未定位则返回未完成。full：用户明确要求通读。缺失/过期摘要均先生成保存。"},
                "sub_questions":{"type":"array","minItems":1,"maxItems":6,"items":{"type":"string"},"description":"1 至 6 个分析维度或子问题；证据按它们分别提取，写出关键术语"},
                "page_slugs":{"type":"array","maxItems":32,"items":{"type":"string"},"description":"已知相关页面 slug，最多 32 个；默认仍先复用摘要，指定 slug 不等于要求通读"},
                "queries":{"type":"array","maxItems":4,"items":{"type":"string"},"description":"用于找页的检索词，最多 4 条；不给且未指定页面时用 sub_questions 检索"}
            },
            "required":["question","sub_questions"],
            "additionalProperties":false
        })
    }
    fn run(&self, args: &Value, ctx: &ToolContext) -> Result<String> {
        let strings = |key: &str| -> Result<Vec<String>> {
            match args.get(key) {
                None | Some(Value::Null) => Ok(Vec::new()),
                Some(value) => serde_json::from_value(value.clone())
                    .with_context(|| format!("参数 {key} 应为字符串数组")),
            }
        };
        let (provider, provider_name) = ctx
            .runtime
            .provider
            .context("synthesis_provider_unavailable")?;
        crate::knowledge::synthesis::summarize_query(
            ctx.store,
            ctx.conversation_id,
            &crate::knowledge::synthesis::Channel {
                provider,
                provider_name,
                result_budget: ctx.runtime.result_budget,
            },
            &crate::knowledge::synthesis::Request {
                question: arg_str(args, "question")?,
                sub_questions: strings("sub_questions")?,
                page_slugs: strings("page_slugs")?,
                queries: strings("queries")?,
            },
            args.get("reading_mode")
                .and_then(Value::as_str)
                .unwrap_or("summary"),
        )
    }
}

/// 抓取推文长文（只解析，不入库）
pub(super) struct FetchTweetTool;
impl Tool for FetchTweetTool {
    fn name(&self) -> &'static str {
        "fetch_tweet"
    }
    fn description(&self) -> &'static str {
        "通过推文链接抓取长文内容（支持 x.com / twitter.com），返回标题、作者与正文。只获取内容，不写入知识库。"
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type":"object",
            "properties":{"url":{"type":"string","description":"推文链接，必填"}},
            "required":["url"],
            "additionalProperties":false
        })
    }
    fn deferred(&self) -> bool {
        true
    }
    fn run(&self, args: &Value, _ctx: &ToolContext) -> Result<String> {
        let url = arg_str(args, "url")?;
        let t = crate::wiki::fetch_tweet_text(&url)?;
        let mut out = format!("推文 {}：\n", t.tweet_id);
        if let Some(title) = &t.title {
            out.push_str(&format!("标题：{title}\n"));
        }
        if let Some(author) = &t.author_name {
            out.push_str(&format!("作者：{author}\n"));
        }
        out.push_str(&format!("正文：\n{}", t.text));
        Ok(out)
    }
}

/// 通用网页抓取（未来的「下载 URL」能力；只读取文本，不入库）
/// 外网搜索：只在用户显式要求（时效词/搜一下/网上查）时由模型调用。
/// 未启用/未配置/无结果都返回诚实说明，不编造。
pub(super) struct WebSearchTool;
impl Tool for WebSearchTool {
    fn name(&self) -> &'static str {
        "web_search"
    }
    fn description(&self) -> &'static str {
        "搜索外网获取最新/时效信息（新闻、热点）。只在用户明确要求或查时效内容时调用；拿不准先反问是否联网搜。只读，不写入。"
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type":"object",
            "properties":{"query":{"type":"string","description":"搜索关键词"}},
            "required":["query"],
            "additionalProperties":false
        })
    }
    fn deferred(&self) -> bool {
        true
    }
    fn run(&self, args: &Value, ctx: &ToolContext) -> Result<String> {
        let query = arg_str(args, "query")?;
        let mut cfg = ctx.store.web_search_config()?;
        cfg.api_key = ctx.store.resolve_secret_placeholders(&cfg.api_key)?;
        if !cfg.enabled {
            return Ok(
                "外网搜索未启用。请在「设置 → 外网搜索」开启并配置搜索引擎后再试。".to_string(),
            );
        }
        // SearxNG 自托管无需 key；Tavily/Brave 需要。需 key 而未填时给出明确引导。
        if crate::web_search::engine_needs_api_key(&cfg.engine) && cfg.api_key.trim().is_empty() {
            return Ok(format!(
                "外网搜索已启用但引擎「{}」尚未填写 API key。请在「设置 → 外网搜索」填入，或改用无需 key 的 SearxNG。",
                cfg.engine
            ));
        }
        let network = ctx.store.network_settings()?;
        let max = arg_i64(args, "max_results", cfg.max_results).clamp(1, 10) as u32;
        let engine = crate::web_search::build_engine(
            &cfg.engine,
            &cfg.api_key,
            &cfg.base_url,
            &network,
            std::time::Duration::from_secs(20),
        )?;
        let hits = engine.search(&query, max)?;
        if hits.is_empty() {
            return Ok(format!("关于「{query}」未检索到结果。"));
        }
        // Persist every fetched candidate in the exchange. The shared result
        // contract projects a bounded receipt when the complete body cannot fit.
        let mut out = format!("关于「{query}」的外网检索结果（{} 条）：\n", hits.len());
        for (i, h) in hits.iter().enumerate() {
            out.push_str(&format!("{}. {}\n   {}\n   {}\n", i + 1, h.title, h.url, h.snippet));
        }
        Ok(out)
    }
}

pub(super) struct FetchPageTool;
impl Tool for FetchPageTool {
    fn name(&self) -> &'static str {
        "fetch_page"
    }
    fn description(&self) -> &'static str {
        "读取网页正文，保留来源版本；结果过长时按持久回执分页回读，不写入知识库。"
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type":"object",
            "properties":{"url":{"type":"string","description":"http(s) 网页链接，必填"}},
            "required":["url"],
            "additionalProperties":false
        })
    }
    fn deferred(&self) -> bool {
        true
    }
    fn run(&self, args: &Value, _ctx: &ToolContext) -> Result<String> {
        let url = arg_str(args, "url")?;
        fetch_page_plain_text(&url)
    }
}

pub(super) fn fetch_page_plain_text(url: &str) -> Result<String> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        anyhow::bail!("仅支持 http/https 链接");
    }
    let client = crate::ai::provider::shared_blocking_client(20)?;
    let resp = client
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (elsewhen/0.1)")
        .send()
        .context("抓取页面失败")?;
    if !resp.status().is_success() {
        anyhow::bail!("页面返回状态 {}", resp.status());
    }
    let html = resp.text().context("读取页面内容失败")?;
    let text = html_to_text(&html);
    let text = text.trim();
    render_fetched_page(url, text)
}

fn render_fetched_page(url: &str, text: &str) -> Result<String> {
    anyhow::ensure!(!text.is_empty(), "页面没有可读文本内容");
    Ok(json!({
        "url":url,
        "content_hash":crate::storage::knowledge::content_hash(text),
        "total_chars":text.chars().count(),
        "text":text
    }).to_string())
}

/// 极简 HTML → 纯文本：去掉 script/style 与标签，压缩空白
pub(crate) fn html_to_text(html: &str) -> String {
    let mut s = html.to_string();
    for start in ["<script", "<style", "<noscript", "<svg", "<head"] {
        let mut lo = start.to_lowercase();
        let mut hi = start.to_uppercase();
        // 同时处理大小写变体（简化：保留原文，先不用 case 变体）
        let _ = (&mut lo, &mut hi);
        s = strip_blocks(&s, start);
    }
    // 去标签
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    // 压缩空白
    let mut collapsed = String::with_capacity(out.len());
    let mut prev_space = false;
    for ch in out.chars() {
        if ch.is_whitespace() {
            if !prev_space {
                collapsed.push(' ');
            }
            prev_space = true;
        } else {
            collapsed.push(ch);
            prev_space = false;
        }
    }
    collapsed.trim().to_string()
}

pub(crate) fn strip_blocks(s: &str, open: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while !rest.is_empty() {
        match find_case_insensitive(rest, open) {
            None => {
                out.push_str(rest);
                break;
            }
            Some(idx) => {
                out.push_str(&rest[..idx]);
                let after = &rest[idx..];
                let close = after.find("</").and_then(|i| {
                    let tag_end = &after[i + 2..];
                    let name: String = tag_end
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric())
                        .collect();
                    Some(
                        after
                            .find(&format!("</{name}>"))
                            .map(|c| c + name.len() + 3),
                    )
                    .flatten()
                });
                match close {
                    Some(end) => rest = &after[end..],
                    None => {
                        out.push_str(open);
                        rest = &after[open.len()..];
                    }
                }
            }
        }
    }
    out
}

/// 在 haystack 中定位 needle 首次出现（忽略 ASCII 大小写），返回的字节偏移
/// 落在 UTF-8 字符边界上，可直接对原串切片。
/// 不能用 `haystack.to_lowercase().find(needle)`：to_lowercase 会改变编码长度
/// （如 İ→i̇ 从 2 字节变 3 字节），换算回的索引套到原串上会越界或切中字符
/// 中间，导致 panic。
fn find_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    let needle_chars: Vec<char> = needle.chars().map(|c| c.to_ascii_lowercase()).collect();
    if needle_chars.is_empty() {
        return Some(0);
    }
    let n = needle_chars.len();
    for (idx, _) in haystack.char_indices() {
        let fragment: Vec<char> = haystack[idx..]
            .chars()
            .take(n)
            .map(|c| c.to_ascii_lowercase())
            .collect();
        if fragment.len() == n && fragment == needle_chars {
            return Some(idx);
        }
    }
    None
}

#[test]
fn fetched_page_keeps_exact_tail_and_version_for_receipt_readback() {
    let body = format!("{}末尾例外", "正文".repeat(5000));
    let value: Value = serde_json::from_str(&render_fetched_page("https://example.test/article", &body).unwrap()).unwrap();
    assert_eq!(value["text"], body);
    assert_eq!(value["total_chars"], body.chars().count());
    assert_eq!(value["content_hash"], crate::storage::knowledge::content_hash(&body));
}
