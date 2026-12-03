//! bounded 检索契约：选页、摘录匹配与引用（citation）装配。

use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceReference {
    pub snapshot_id: String,
    pub title: String,
    pub locator: Option<String>,
    pub version: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeCitation {
    pub page_slug: String,
    #[serde(default)]
    pub content_hash: String,
    pub title: String,
    pub excerpt: String,
    pub reason: String,
    pub applicable_when: String,
    pub strength: String,
    pub category: String,
    pub sources: Vec<SourceReference>,
    pub event_ids: Vec<String>,
}

/// 孵化闸门（提案 2026-10-19-clip-incubation-and-negative-knowledge）：
/// `source`/`note` 页的 `opinion` 缺省语义由「NULL=缺省认可」收紧为
/// 「NULL=孵化中」。闸门只拦**自动投递**（素材编译、知识召回、引用挂载、
/// 依据校验）；**按需读取**（get_wiki_page 工具、用户显式 @wiki 引用、
/// 派生稿采用核对）豁免——用户显式意志高于孵化状态。
pub fn participating(page: &WikiPage) -> bool {
    page.kind != "work_item"
        && !page.tags.iter().any(|t| t.starts_with("work-item-id:"))
        && page.status != "archived"
        && (page.kind != "source" && page.kind != "note" && page.kind != "query_result"
            || page.opinion.as_deref() == Some("endorse"))
}

/// 同谓词的 SQL 形态（`alias` 为 wiki_pages 的表别名或表名）。
pub(crate) fn sql_participating(alias: &str) -> String {
    format!(
        "({alias}.kind<>'work_item' AND NOT EXISTS(SELECT 1 FROM json_each({alias}.tags) t WHERE t.value LIKE 'work-item-id:%') AND {alias}.status<>'archived' AND ({alias}.kind NOT IN ('source','note','query_result') \
         OR {alias}.opinion='endorse'))"
    )
}

pub(crate) fn shorten(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

pub(crate) fn explicit_read_receipt(message: &ContextMessage) -> bool {
    message.role == "tool"
        || message.role == "system"
            && [
                "工具「search_knowledge_base」执行结果：",
                "工具「get_wiki_page」执行结果：",
                "工具「synthesize_knowledge」执行结果：",
                "Result of tool \"search_knowledge_base\": ",
                "Result of tool \"get_wiki_page\": ",
                "Result of tool \"synthesize_knowledge\": ",
            ]
            .iter()
            .any(|prefix| message.content.starts_with(prefix))
}

/// 挂载摘要：AI 产出的 summary 优先（截到 240 字符上限内），空则退回
/// 正文前 120 字符预览。挂载与 select_knowledge 共用该字段。
pub(crate) fn mount_summary(summary: &str, content_md: &str) -> String {
    let trimmed = summary.trim();
    if trimmed.is_empty() {
        shorten(content_md, 120)
    } else {
        shorten(trimmed, 240)
    }
}

pub(crate) fn query_terms(query: &str) -> Vec<String> {
    let query = shorten(query, 3000).to_lowercase();
    let mut terms = Vec::new();
    for word in query.split(|c: char| !c.is_alphanumeric()) {
        let chars: Vec<char> = word.chars().collect();
        if chars.iter().all(char::is_ascii) {
            if (2..=60).contains(&chars.len()) {
                terms.push(word.to_string());
            }
        } else {
            for group in chars.windows(2) {
                let term: String = group.iter().collect();
                if ![
                    "今天", "什么", "怎么", "如何", "一下", "这个", "可以", "请问", "是否", "我的",
                    "有关", "帮我", "关于", "最近", "哪些", "事情", "记录",
                ]
                .contains(&term.as_str())
                {
                    terms.push(term);
                }
            }
        }
    }
    let mut seen = HashSet::new();
    terms.retain(|t| seen.insert(t.clone()));
    terms.truncate(40);
    // Small, transparent vocabulary expansion complements literal matching.
    // Keep originals first and avoid asking a model just to find candidates.
    for group in [
        &["受众", "人群", "目标用户", "audience"][..],
        &["流量", "曝光", "触达", "traffic"][..],
        &["花费", "开销", "费用", "成本", "cost"][..],
        &["重试", "再试", "retry"][..],
        &["事务", "transaction"][..],
        &["备份", "backup"][..],
        &["截止", "到期", "deadline"][..],
    ] {
        if group.iter().any(|word| query.contains(word)) {
            for word in group {
                if seen.insert((*word).to_owned()) {
                    terms.push((*word).to_owned());
                }
            }
        }
    }
    terms.truncate(64);
    terms
}

/// Fuse a bounded set of model-authored paraphrases without another paid call.
/// Every route uses the same eligibility checks; one hit never becomes evidence
/// merely because several rewrites retrieved it.
pub(crate) fn select_knowledge_variants(
    store: &Store,
    queries: &[String],
    budget: usize,
) -> Result<Vec<SearchHit>> {
    anyhow::ensure!(
        !queries.is_empty() && queries.len() <= 4,
        "knowledge_query_limit"
    );
    let mut ranked = std::collections::HashMap::<String, (f64, SearchHit)>::new();
    let mut seen = HashSet::new();
    for query in queries {
        let query = query.trim();
        anyhow::ensure!(
            !query.is_empty() && query.chars().count() <= 3000,
            "knowledge_query_invalid"
        );
        if !seen.insert(query.to_lowercase()) {
            continue;
        }
        for (index, hit) in select_hits(store, query, true, 12000)?
            .into_iter()
            .enumerate()
        {
            let entry = ranked
                .entry(hit.citation.page_slug.clone())
                .or_insert((0.0, hit));
            entry.0 += 1.0 / (60.0 + index as f64);
        }
    }
    let mut ranked: Vec<_> = ranked.into_values().collect();
    ranked.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then(a.1.citation.page_slug.cmp(&b.1.citation.page_slug))
    });
    fit(
        ranked.into_iter().map(|(_, hit)| hit).take(12),
        budget.min(12000),
        usize::MAX,
    )
}

/// 页级 TL;DR 只服务超过这个长度的页：更短的页检索时直接整页返回
/// （`matching_excerpt` 的 1000 字符窗口），摘要只会让它从全文退化。
pub(crate) const TLDR_MIN_CHARS: usize = 1000;
/// 有 TL;DR 时搜索结果里的原文命中片段长度：摘要负责「这页讲什么」，
/// 片段负责「命中处原文怎么说」。
pub(crate) const TLDR_HIT_CHARS: usize = 240;

/// 搜索命中：引用本体加上只在搜索路径返回的导航信息。
pub(crate) struct SearchHit {
    pub(crate) citation: KnowledgeCitation,
    /// 页面正文总字符数。
    pub(crate) total_chars: usize,
    /// `citation.excerpt` 在页内的起始字符偏移；excerpt 就是整页时为 None。
    pub(crate) hit_offset: Option<usize>,
    /// 页级 TL;DR：生成摘要，不是原文。只有长页、且摘要对应当前正文版本时才有。
    pub(crate) generated_summary: Option<String>,
}

impl SearchHit {
    /// 生成摘要随结果返回时占用的字符数（含 JSON 键的少量开销）。
    fn summary_cost(&self) -> usize {
        self.generated_summary
            .as_ref()
            .map_or(0, |summary| summary.chars().count() + 40)
    }
}

/// 按预算装入命中：引用的序列化长度加上随结果返回的生成摘要，合计不超过
/// `budget` 字符；装不下的跳过，继续尝试后面的，至多 `max` 条。
fn fit(hits: impl Iterator<Item = SearchHit>, budget: usize, max: usize) -> Result<Vec<SearchHit>> {
    let mut selected: Vec<SearchHit> = Vec::new();
    let mut summaries = 0usize;
    for hit in hits {
        let cost = hit.summary_cost();
        let mut citations: Vec<&KnowledgeCitation> =
            selected.iter().map(|chosen| &chosen.citation).collect();
        citations.push(&hit.citation);
        if serde_json::to_string(&citations)?.chars().count() + summaries + cost <= budget {
            summaries += cost;
            selected.push(hit);
        }
        if selected.len() == max {
            break;
        }
    }
    Ok(selected)
}

/// Select the most relevant full-text window instead of always citing the intro.
/// 返回 (摘录, 窗口在页内的起始字符偏移)；整页不超过 `limit` 时摘录就是全文，
/// 偏移为 None。窗口本身是逐字原文，省略号只标在两端。
pub(crate) fn matching_excerpt(
    text: &str,
    terms: &[String],
    limit: usize,
) -> (String, Option<usize>) {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= limit {
        return (text.into(), None);
    }
    let width = limit.saturating_sub(2).max(1);
    let step = (width / 2).max(1);
    let mut best = (0usize, 0usize);
    for start in (0..chars.len()).step_by(step) {
        let window = chars[start..(start + width).min(chars.len())]
            .iter()
            .collect::<String>()
            .to_lowercase();
        let score = terms
            .iter()
            .filter(|term| window.contains(term.as_str()))
            .count();
        if score > best.0 {
            best = (score, start);
        }
    }
    let end = (best.1 + width).min(chars.len());
    (
        format!(
            "{}{}{}",
            if best.1 > 0 { "…" } else { "" },
            chars[best.1..end].iter().collect::<String>(),
            if end < chars.len() { "…" } else { "" }
        ),
        Some(best.1),
    )
}

/// Fetches at most 80 candidate rows. The serialized result, including metadata
/// and provenance, fits the caller's character budget; empty is a valid result.
/// Excerpts are always verbatim page text.
pub fn select_knowledge(
    store: &Store,
    query: &str,
    _task: &str,
    budget: usize,
) -> Result<Vec<KnowledgeCitation>> {
    Ok(select_hits(store, query, false, budget)?
        .into_iter()
        .map(|hit| hit.citation)
        .collect())
}

/// 词法索引给出的候选页；索引不可用时是 None。索引出错不算检索失败：只在
/// 本次运行里提示一次（不带细节——错误文本可能含查询词的编码），细节走
/// 调试日志。
fn indexed_candidates(
    store: &Store,
    terms: &[String],
    active_query: bool,
    offset: usize,
) -> Option<Vec<WikiPage>> {
    use std::sync::atomic::{AtomicBool, Ordering};
    static REPORTED: AtomicBool = AtomicBool::new(false);
    match store.wiki_search_candidates_page(terms, active_query, offset) {
        Ok(Some(pages)) if pages.is_empty() && offset == 0 => None,
        Ok(pages) => pages,
        Err(error) => {
            if !REPORTED.swap(true, Ordering::Relaxed) {
                crate::logging::log_always(
                    "[wiki-search] 词法索引不可用，检索改用全文扫描（本次运行只提示一次）",
                );
            }
            crate::logging::log_debug(&format!("[wiki-search] 索引查询失败：{error:#}"));
            None
        }
    }
}

/// 候选页的扫描路径：在全部可参与页面的文本上逐词 `instr`，按命中词数排序
/// （主题文本计 4、正文计 1）取前 80。词法索引（`storage/wiki/search.rs`）给出
/// 同样的候选；它不可用时走这里。
pub(crate) fn scan_candidates(store: &Store, terms: &[String]) -> Result<Vec<WikiPage>> {
    scan_candidates_scoped(store, terms, false, 0)
}

fn scan_candidates_scoped(
    store: &Store,
    terms: &[String],
    active_query: bool,
    offset: usize,
) -> Result<Vec<WikiPage>> {
    let prominent = "lower(title||' '||tags||' '||COALESCE((SELECT applicable_when FROM knowledge_metadata WHERE page_id=wiki_pages.id),''))";
    let predicates=terms.iter().enumerate().map(|(i,_)|format!("instr(lower(title||' '||tags||' '||summary||' '||content_md||' '||COALESCE((SELECT applicable_when FROM knowledge_metadata WHERE page_id=wiki_pages.id),'')),?{})>0",i+1)).collect::<Vec<_>>().join(" OR ");
    let score = terms
        .iter()
        .enumerate()
        .map(|(i, _)| {
            format!(
                "4*(instr({prominent},?{n})>0)+(instr(lower(content_md),?{n})>0)",
                n = i + 1
            )
        })
        .collect::<Vec<_>>()
        .join("+");
    let sql = format!(
        "SELECT {} FROM wiki_pages WHERE {eligible}
        AND ({predicates}) ORDER BY ({score}) DESC,last_seen_at DESC,id LIMIT 80 OFFSET {offset}",
        crate::storage::WIKI_PAGE_COLS,
        eligible = if active_query {
            "(status<>'archived' AND COALESCE(opinion,'')<>'reject')".to_string()
        } else {
            sql_participating("wiki_pages")
        }
    );
    Ok(store
        .connection
        .prepare(&sql)?
        .query_map(
            rusqlite::params_from_iter(terms.iter()),
            crate::storage::map_wiki_page,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// `search` 为真时（只有搜索工具这条路径），已有页级 TL;DR 的长页只带短的
/// 原文命中片段，摘要作为 `generated_summary` 单独返回并计入预算，一次搜索
/// 能覆盖更多页。其余调用方始终拿到 1000 字符的原文词窗，不会把生成摘要
/// 当成原文摘录。
fn select_hits(store: &Store, query: &str, search: bool, budget: usize) -> Result<Vec<SearchHit>> {
    select_hits_bounded(store, query, search, budget.min(12000), 12, 6)
}

/// Internal discovery batch for summary scheduling. This larger collection is
/// never a provider result; summary serialization has its own token boundary.
pub(crate) fn select_summary_candidate_page(
    store: &Store,
    query: &str,
    offset: usize,
) -> Result<(Vec<SearchHit>, bool)> {
    select_hit_page(store, query, true, 80, offset)
}

fn select_hits_bounded(
    store: &Store,
    query: &str,
    search: bool,
    budget: usize,
    ranked_limit: usize,
    result_limit: usize,
) -> Result<Vec<SearchHit>> {
    let (hits, _) = select_hit_page(store, query, search, ranked_limit, 0)?;
    fit(hits.into_iter(), budget, result_limit)
}

fn select_hit_page(
    store: &Store,
    query: &str,
    search: bool,
    ranked_limit: usize,
    offset: usize,
) -> Result<(Vec<SearchHit>, bool)> {
    let terms = query_terms(query);
    if terms.is_empty() {
        return Ok((vec![], false));
    }
    // 候选页优先由词法索引给出（与扫描同语义、同顺序）；索引还没追平、有词项
    // 无法表达、或索引这一步出了任何错，都回落到在全部正文上扫描。
    let pages = match indexed_candidates(store, &terms, search, offset) {
        Some(pages) => pages,
        None => scan_candidates_scoped(store, &terms, search, offset)?,
    };
    let more = pages.len() == 80;
    let mut ranked = Vec::new();
    for page in pages {
        let metadata = store.knowledge_metadata(&page.slug)?;
        let indexed = format!(
            "{} {} {}",
            page.title,
            page.tags.join(" "),
            metadata.applicable_when
        )
        .to_lowercase();
        let body = page.content_md.to_lowercase();
        let prominent = terms
            .iter()
            .filter(|t| indexed.contains(t.as_str()))
            .count();
        let body_hits = terms.iter().filter(|t| body.contains(t.as_str())).count();
        if prominent == 0 && body_hits == 0 {
            continue;
        }
        // Applicability is returned with each citation for the answering model
        // to assess. Lexical overlap with conditions is not proof of semantic fit.
        let make_citation = if search {
            citation_for_page_explicit
        } else {
            citation_for_page
        };
        if let Some(mut citation) = make_citation(
            store,
            &page,
            format!("问题与页面主题/正文匹配（{} 处主题线索）", prominent),
            1000,
        )? {
            // 分层检索第一跳：摘要与原文分开供给。excerpt 永远是逐字原文；
            // 搜索路径上有 TL;DR 的长页把原文窗口缩到命中片段，省下的预算
            // 让一次搜索覆盖更多页。深读走 get_wiki_page（可从命中处开始）。
            let total_chars = page.content_md.chars().count();
            let generated_summary = if search && total_chars > TLDR_MIN_CHARS {
                store.page_tldr_at(&page.id, &citation.content_hash)?
            } else {
                None
            };
            let (excerpt, hit_offset) = matching_excerpt(
                &page.content_md,
                &terms,
                if generated_summary.is_some() {
                    TLDR_HIT_CHARS
                } else {
                    1000
                },
            );
            if search
                && matches!(page.kind.as_str(), "source" | "note")
                && page.opinion.as_deref() != Some("endorse")
            {
                citation.category = "来源材料/未认可".into();
            }
            citation.excerpt = excerpt;
            ranked.push((
                prominent * 4 + body_hits.min(10),
                SearchHit {
                    citation,
                    total_chars,
                    hit_offset,
                    generated_summary,
                },
            ));
        }
    }
    ranked.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(a.1.citation.page_slug.cmp(&b.1.citation.page_slug))
    });
    Ok((
        ranked
            .into_iter()
            .map(|(_, hit)| hit)
            .take(ranked_limit)
            .collect(),
        more,
    ))
}

/// 造引用的默认通道：孵化闸门生效（自动投递路径：召回、挂载、依赖核验、
/// 维护）。孵化中（source/note 页 opinion 为 NULL）不产出引用。
pub fn citation_for_page(
    store: &Store,
    page: &WikiPage,
    reason: String,
    excerpt_limit: usize,
) -> Result<Option<KnowledgeCitation>> {
    citation_for_page_inner(store, page, reason, excerpt_limit, false)
}

/// 造引用的显式意志通道：豁免孵化闸门（用户明确打开页面、派生稿采用前
/// 核对）。仍排除归档与否定页——显式意志不推翻已做的决定。
pub fn citation_for_page_explicit(
    store: &Store,
    page: &WikiPage,
    reason: String,
    excerpt_limit: usize,
) -> Result<Option<KnowledgeCitation>> {
    citation_for_page_inner(store, page, reason, excerpt_limit, true)
}

fn citation_for_page_inner(
    store: &Store,
    page: &WikiPage,
    reason: String,
    excerpt_limit: usize,
    allow_incubating: bool,
) -> Result<Option<KnowledgeCitation>> {
    if page.kind == "work_item"
        || page.tags.iter().any(|t| t.starts_with("work-item-id:"))
        || page.status == "archived"
        || page.opinion.as_deref() == Some("reject")
        || (!allow_incubating && !participating(page))
        || dependencies::stale(store, &page.id)?
    {
        return Ok(None);
    }
    let snapshots = store.page_source_snapshots(&page.slug)?;
    for snapshot in &snapshots {
        if !queue::usable(store, snapshot)? {
            return Ok(None);
        }
        let latest: i64 = store.connection.query_row(
            "SELECT MAX(version) FROM knowledge_snapshots WHERE source_id=?1",
            [&snapshot.source_id],
            |r| r.get(0),
        )?;
        if snapshot.version != latest {
            return Ok(None);
        }
    }
    let mut event_ids = Vec::new();
    for id in &page.source_event_ids {
        if !store.recordable_event(id)?
            || !store.memory_event_visible(id)?
            || store.memory_source_suppressed("event", id)?
        {
            return Ok(None);
        }
        event_ids.push(id.clone());
    }
    event_ids.truncate(8);
    // Unattributed generated prose is not evidence. Explicit directory reports
    // retain their file:// origin without importing an entire directory.
    // 2026-11-02：曾尝试豁免 kind=topic，但破坏既有契约
    // （keeps_free_notes_unattributed：无归因自由笔记不可作引用/依据），
    // 改为在派生创建侧降级处理（dependencies::capture_for_derivative）。
    if snapshots.is_empty() && event_ids.is_empty() && page.source_url.is_none() {
        return Ok(None);
    }
    let metadata = store.knowledge_metadata(&page.slug)?;
    let sources = snapshots
        .into_iter()
        .take(8)
        .map(|s| SourceReference {
            snapshot_id: s.id,
            title: shorten(&s.title, 100),
            locator: s.locator,
            version: s.version,
        })
        .collect::<Vec<_>>();
    Ok(Some(KnowledgeCitation {
        page_slug: page.slug.clone(),
        content_hash: content_hash(&page.content_md),
        title: shorten(&page.title, 100),
        excerpt: shorten(&page.content_md, excerpt_limit.min(2500)),
        reason,
        applicable_when: shorten(&metadata.applicable_when, 600),
        strength: metadata.strength,
        category: if !sources.is_empty() {
            "外部材料或基于材料的推断"
        } else if page.source_url.is_some() {
            "项目或外部来源报告（AI 推断）"
        } else if matches!(
            page.kind.as_str(),
            "insight" | "method" | "case" | "principle"
        ) || page.tags.iter().any(|t| t == "topic-plan")
        {
            "AI 推断"
        } else {
            "用户记录"
        }
        .into(),
        sources,
        event_ids,
    }))
}

/// A model response may arrive after the user changes the page or its sources.
/// Only the exact material still eligible at that point can be a verified citation.
pub fn current_candidates(
    store: &Store,
    candidates: &[KnowledgeCitation],
) -> Result<Vec<KnowledgeCitation>> {
    current_candidates_scoped(store, candidates, &[])
}

/// Only the conversation caller supplies candidates actually delivered by read
/// tools. Automatic consumers retain the default endorsement gate.
pub(crate) fn current_candidates_scoped(
    store: &Store,
    candidates: &[KnowledgeCitation],
    explicit: &[KnowledgeCitation],
) -> Result<Vec<KnowledgeCitation>> {
    let mut current = Vec::new();
    for candidate in candidates {
        let Some(page) = store.get_wiki_page(&candidate.page_slug)? else {
            continue;
        };
        let make_citation = if explicit.iter().any(|item| {
            item.page_slug == candidate.page_slug && item.content_hash == candidate.content_hash
        }) {
            citation_for_page_explicit
        } else {
            citation_for_page
        };
        let Some(fresh) = make_citation(store, &page, String::new(), 0)? else {
            continue;
        };
        if fresh.content_hash == candidate.content_hash
            && fresh.strength == candidate.strength
            && fresh.applicable_when == candidate.applicable_when
            && fresh.event_ids == candidate.event_ids
            && fresh
                .sources
                .iter()
                .map(|s| &s.snapshot_id)
                .eq(candidate.sources.iter().map(|s| &s.snapshot_id))
        {
            current.push(candidate.clone());
        }
    }
    Ok(current)
}

pub fn context_text(candidates: &[KnowledgeCitation]) -> Result<String> {
    if candidates.is_empty() {
        return Ok("没有适用的已核验知识材料；允许不引用，不得声称已找到依据。".into());
    }
    Ok(format!("知识选材：\n{}", tool_context(candidates)?))
}

pub(crate) fn context_text_for_run(
    store: &Store,
    candidates: &[KnowledgeCitation],
) -> Result<String> {
    if candidates.is_empty() {
        return store.render_supplement_instruction("knowledge_empty", &[]);
    }
    // This prefix is an existing evidence envelope consumed by bind.rs.
    // Its JSON and historical spelling remain protocol, not display text.
    context_text(candidates)
}

/// Mount bounded discovery summaries, upgrading short pages to their complete
/// text when the same budget permits. Summaries are explicitly labelled so they
/// cannot be mistaken for a complete reading of the source's requirements.
/// 返回 (挂载文本, 命中页 slug 列表)：列表供 knowledge_mounted 事件
/// 与健康巡检统计投递面。
pub fn summary_mount(
    store: &Store,
    query: &str,
    max_pages: usize,
) -> Result<(String, Vec<String>)> {
    const MOUNT_CHAR_LIMIT: usize = 3000;
    const SHORT_PAGE_CHAR_LIMIT: usize = 1200;
    let warnings = super::negative::select_warnings(store, &[query.to_owned()], 1200)?;
    let candidates = select_knowledge(store, query, "conversation", 2400)?;
    let mut slim = Vec::new();
    let mut bodies = Vec::new();
    let mut reading = serde_json::Map::new();
    for citation in candidates.into_iter().take(max_pages) {
        let Some(page) = store.get_wiki_page(&citation.page_slug)? else {
            continue;
        };
        let mut mounted = citation;
        mounted.excerpt = mount_summary(&page.summary, &page.content_md);
        if mounted.excerpt.trim().is_empty() {
            continue;
        }
        reading.insert(
            mounted.page_slug.clone(),
            serde_json::json!({"coverage":"summary","total_chars":page.content_md.chars().count()}),
        );
        slim.push(mounted);
        bodies.push(page.content_md);
    }
    let envelope = |items: &[KnowledgeCitation],
                    reading: &serde_json::Map<String, serde_json::Value>| {
        serde_json::json!({"knowledge_candidates": items, "knowledge_reading": reading, "knowledge_warnings": warnings}).to_string()
    };
    while !slim.is_empty() && envelope(&slim, &reading).chars().count() > MOUNT_CHAR_LIMIT {
        if let Some(removed) = slim.pop() {
            reading.remove(&removed.page_slug);
        }
        bodies.pop();
    }
    if slim.is_empty() && warnings.is_empty() {
        return Ok((String::new(), Vec::new()));
    }
    // Preserve the discovery set before spending spare space on full bodies.
    // Do not truncate a full body to make it fit: it would conceal constraints.
    for index in 0..slim.len() {
        if bodies[index].chars().count() > SHORT_PAGE_CHAR_LIMIT {
            continue;
        }
        let summary = std::mem::replace(&mut slim[index].excerpt, bodies[index].clone());
        let slug = slim[index].page_slug.clone();
        reading.get_mut(&slug).unwrap()["coverage"] = "full".into();
        if envelope(&slim, &reading).chars().count() > MOUNT_CHAR_LIMIT {
            slim[index].excerpt = summary;
            reading.get_mut(&slug).unwrap()["coverage"] = "summary".into();
        }
    }
    let slugs = slim.iter().map(|c| c.page_slug.clone()).collect();
    let text = format!("知识选材：\n{}", envelope(&slim, &reading));
    Ok((text, slugs))
}
