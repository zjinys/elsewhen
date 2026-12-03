//! 页级 TL;DR 摘要索引的后台生成（分层检索第一层）。
//!
//! 检索第一跳只需要「这页讲什么、适用什么」的目录级信息；摘要由后台 tick
//! 为缺 TL;DR 的长页逐一生成（每 tick 至多 2 页）。索引是尽力而为的加速层，
//! 查询与后台共用结构化生成、租约及全文覆盖验证。
//!
//! 边界：
//! - 只为**可引用**的页生成（`citation_for_page` 通过）。TL;DR 只在检索命中
//!   可引用页之后才被读取；记事本、孵化中、已否定、来源失效的页既不需要
//!   摘要，也不应被后台送给模型。
//! - 退避账本 `page_tldr_backoff`：生成失败的页按次数拉长退避，并且最近一次
//!   失败后整个回填冷却一段时间——不在每个 tick 重复请求。当前不可引用的页
//!   延后一小时再核对，不反复占用候选名额。
//! - 摘要锚定页面 content_hash；正文变化由迁移 83 的触发器删行，回填重建。
//! - 摘要是生成物：记录生成时实际读到的范围（basis），检索侧单独标注，
//!   不进入原文摘录。

use crate::ai::provider::AiProvider;
use crate::knowledge::select::TLDR_MIN_CHARS;
use crate::storage::{Store, WikiPage};
use anyhow::Result;
use rusqlite::OptionalExtension;

/// 每 tick 最多生成的页数：渐进补完，不挤占同一 tick 的其他任务。
const PAGES_PER_TICK: usize = 2;
/// 每 tick 最多核对多少个候选的引用资格（每次核对要读整页）。
const MAX_ELIGIBILITY_CHECKS: usize = 100;
/// 一次生成失败后，整个回填停多久。
const FAILURE_COOLDOWN_SECS: i64 = 600;
pub(crate) fn run_page_tldr_backfill(store: &Store, provider: &dyn AiProvider) -> Result<i64> {
    if !store.automatic_knowledge_processing_allowed()?
        || store.page_tldr_recently_failed(FAILURE_COOLDOWN_SECS)?
    {
        return Ok(0);
    }
    let mut generated = 0i64;
    for (page, hash) in eligible_pages(store)? {
        match generate(store, provider, &page, &hash) {
            Ok(()) => generated += 1,
            // 生成期间页面被改：这份摘要属于旧正文，丢弃即可，不算失败；
            // 新版本仍是候选，下个 tick 再生成。
            Err(error)
                if error.to_string().contains("page_tldr_version_changed")
                    || error.to_string().contains("page_summary_source_changed") => {}
            Err(error) => {
                // 不把回复正文或页面原文写进日志。
                crate::logging::log_always(&format!(
                    "[page-tldr] 页面 {} 摘要未生成，退避后重试：{error:#}",
                    page.slug
                ));
                store.record_page_tldr_failure(&page.id, &hash)?;
                // 多半是上游故障：本 tick 不再对下一页重复请求。
                break;
            }
        }
    }
    if generated > 0 {
        crate::logging::log_always(&format!("[page-tldr] 本轮生成 {generated} 条页摘要"));
    }
    Ok(generated)
}

/// 预筛候选里真正可引用的前几页，连同各自的正文哈希。核对过但不可引用的页
/// 记入退避账本，下次查询不再出现——既不重复核对，也不挡住排在后面的页。
fn eligible_pages(store: &Store) -> Result<Vec<(WikiPage, String)>> {
    const BATCH: usize = 50;
    let mut eligible = Vec::new();
    let mut checked = 0;
    let mut offset: usize = store.connection.query_row(
        "SELECT CAST(payload AS INTEGER) FROM knowledge_synthesis_checkpoints WHERE task_key='background-page-summary-scan' AND node_key='cursor'",
        [], |row| row.get::<_, i64>(0)).optional()?.unwrap_or(0).max(0) as usize;
    while eligible.len() < PAGES_PER_TICK && checked < MAX_ELIGIBILITY_CHECKS {
        // Resume a bounded scan; current ready rows must not starve later pages.
        let slugs = store.page_summary_candidates(TLDR_MIN_CHARS, BATCH, offset, true)?;
        if slugs.is_empty() {
            offset = 0;
            break;
        }
        for slug in slugs {
            if checked >= MAX_ELIGIBILITY_CHECKS {
                break;
            }
            checked += 1;
            let Some(page) = store.get_wiki_page(&slug)? else {
                continue;
            };
            let hash = crate::storage::knowledge::content_hash(&page.content_md);
            if crate::knowledge::citation_for_page(store, &page, String::new(), 0)?.is_some() {
                offset += 1;
                if crate::knowledge::query_summary::resolve(store, &page.slug)?.generation
                    == "ready"
                {
                    continue;
                }
                eligible.push((page, hash));
                if eligible.len() == PAGES_PER_TICK {
                    break;
                }
            } else {
                store.defer_page_tldr(&page.id, &hash)?;
            }
        }
    }
    store.connection.execute(
        "INSERT INTO knowledge_synthesis_checkpoints(task_key,node_key,node_type,content_hash,payload,status,updated_at)
         VALUES('background-page-summary-scan','cursor','summary-scan','',CAST(?1 AS TEXT),'complete',?2)
         ON CONFLICT(task_key,node_key) DO UPDATE SET payload=excluded.payload,updated_at=excluded.updated_at",
        rusqlite::params![offset as i64, chrono::Utc::now().to_rfc3339()])?;
    Ok(eligible)
}

fn generate(store: &Store, provider: &dyn AiProvider, page: &WikiPage, hash: &str) -> Result<()> {
    anyhow::ensure!(
        crate::storage::knowledge::content_hash(&page.content_md) == hash,
        "page_summary_source_changed"
    );
    // Eligibility remains the background gate. Generation and query consumers
    // share the version/specification lease and structured cache.
    let mut allowance = crate::knowledge::query_summary::Allowance::for_query(
        store,
        "background-page-summary",
        &format!("{}:{hash}", page.slug),
        "summary",
        &[(page.slug.clone(), hash.to_owned())],
    )?;
    let _scope = allowance.enter(store);
    let result = crate::knowledge::query_summary::ensure(
        store,
        &crate::knowledge::synthesis::Channel {
            provider,
            provider_name: "background-page-summary",
            result_budget: None,
        },
        &page.slug,
        &mut allowance,
    );
    allowance.page_status(
        store,
        &page.slug,
        if result.is_ok() { "ready" } else { "failed" },
    )?;
    allowance.finish(
        store,
        if result.is_ok() {
            "summaries_ready"
        } else {
            "partial"
        },
    )?;
    result?;
    Ok(())
}
