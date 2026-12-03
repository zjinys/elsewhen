//! Versioned knowledge-to-knowledge edges; originals use immutable snapshots.
use crate::storage::{Store, WikiPage, knowledge::content_hash};
use anyhow::{Context, Result, ensure};
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Basis {
    pub page_id: String,
    pub hash: String,
}

fn basis(store: &Store, page: &WikiPage) -> Result<String> {
    let meta = store.knowledge_metadata(&page.slug)?;
    let edges = edges(store, &page.id)?;
    Ok(content_hash(&serde_json::to_string(&serde_json::json!({
        "content":page.content_md,"status":page.status,"opinion":page.opinion,
        "events":page.source_event_ids,"sources":store.page_source_snapshots(&page.slug)?.iter().map(|s|&s.id).collect::<Vec<_>>(),
        "applicable":meta.applicable_when,"strength":meta.strength,"edges":edges
    }))?))
}

fn edges(store: &Store, id: &str) -> Result<Vec<(String, Option<String>)>> {
    Ok(store.connection.prepare("SELECT upstream_id,basis FROM knowledge_dependencies WHERE page_id=?1 ORDER BY upstream_id")?
        .query_map([id], |r| Ok((r.get(0)?,r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn state(store: &Store, page_id: &str) -> Result<serde_json::Value> {
    let mut values = Vec::new();
    let rows=store.connection.prepare("WITH RECURSIVE parents(id) AS (SELECT ?1 UNION SELECT d.upstream_id FROM knowledge_dependencies d JOIN parents p ON d.page_id=p.id)
        SELECT d.upstream_id,d.basis FROM knowledge_dependencies d JOIN parents p ON d.page_id=p.id ORDER BY d.page_id,d.upstream_id")?
        .query_map([page_id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, old) in rows {
        let current = basis(store, &page_by_id(store, &id)?)?;
        values.push((id, old, current));
    }
    Ok(serde_json::to_value(values)?)
}

fn page_by_id(store: &Store, id: &str) -> Result<WikiPage> {
    let slug: String =
        store
            .connection
            .query_row("SELECT slug FROM wiki_pages WHERE id=?1", [id], |r| {
                r.get(0)
            })?;
    store.get_wiki_page(&slug)?.context("上游知识页不存在")
}

pub(crate) fn stale(store: &Store, page_id: &str) -> Result<bool> {
    Ok(store.connection.query_row("WITH RECURSIVE parents(id) AS (SELECT ?1 UNION SELECT d.upstream_id FROM knowledge_dependencies d JOIN parents p ON d.page_id=p.id)
        SELECT EXISTS(SELECT 1 FROM knowledge_dependencies d JOIN parents a ON a.id=d.page_id JOIN wiki_pages p ON p.id=d.upstream_id JOIN wiki_pages child ON child.id=d.page_id
        WHERE d.basis_epoch IS NULL OR d.basis_epoch<>p.knowledge_epoch OR p.status='archived' OR p.opinion='reject' OR p.kind='work_item' OR EXISTS(SELECT 1 FROM json_each(p.source_event_ids) ev JOIN input_records c ON c.source='task_result' AND json_extract(c.todo_context,'$.corrects_event_id')=ev.value) OR (child.kind<>'query_result' AND p.kind IN ('source','note','query_result') AND COALESCE(p.opinion,'')<>'endorse'))",[page_id],|r|r.get(0))?)
}

/// Explicit query results retain version edges even for raw unendorsed pages.
/// This exception belongs to that artifact, never automatic knowledge recall.
pub(crate) fn bind_explicit_query(store: &Store, page_id: &str, slugs: &[String]) -> Result<()> {
    ensure!(
        !store.connection.is_autocommit(),
        "query dependencies require transaction"
    );
    let kind: String =
        store
            .connection
            .query_row("SELECT kind FROM wiki_pages WHERE id=?1", [page_id], |r| {
                r.get(0)
            })?;
    ensure!(
        kind == "query_result",
        "explicit dependencies require query result"
    );
    for slug in slugs {
        let page = store.get_wiki_page(slug)?.context("query source missing")?;
        ensure!(
            super::select::citation_for_page_explicit(store, &page, "query dependency".into(), 0)?
                .is_some(),
            "query source ineligible"
        );
        let cycle:bool=store.connection.query_row("WITH RECURSIVE parents(id) AS (SELECT ?1 UNION SELECT d.upstream_id FROM knowledge_dependencies d JOIN parents p ON d.page_id=p.id) SELECT EXISTS(SELECT 1 FROM parents WHERE id=?2)",params![page.id,page_id],|r|r.get(0))?;
        ensure!(!cycle, "knowledge dependency cycle");
        store.connection.execute("INSERT INTO knowledge_dependencies(page_id,upstream_id,basis,basis_epoch) VALUES(?1,?2,?3,(SELECT knowledge_epoch FROM wiki_pages WHERE id=?2))",params![page_id,page.id,basis(store,&page)?])?;
    }
    Ok(())
}

/// Upgrade known v8 hashes once. Unknown historical bases remain unknown.
pub(crate) fn backfill_epochs(store: &Store) -> Result<()> {
    let tx = rusqlite::Transaction::new_unchecked(
        &store.connection,
        rusqlite::TransactionBehavior::Immediate,
    )?;
    let rows=store.connection.prepare("SELECT page_id,upstream_id,basis FROM knowledge_dependencies WHERE basis_epoch IS NULL AND basis IS NOT NULL")?
        .query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for (page, id, old) in rows {
        let current = basis(store, &page_by_id(store, &id)?)?;
        store.connection.execute("UPDATE knowledge_dependencies SET basis_epoch=CASE WHEN ?3=?4 THEN (SELECT knowledge_epoch FROM wiki_pages WHERE id=?2) ELSE -1 END WHERE page_id=?1 AND upstream_id=?2",params![page,id,old,current])?;
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn capture(store: &Store, slugs: &[String]) -> Result<Vec<Basis>> {
    let mut out = Vec::new();
    for slug in slugs {
        let p = store.get_wiki_page(slug)?.context("上游知识页不存在")?;
        ensure!(p.kind != "work_item", "任务过程不能作为知识依据");
        if !store.source_history(slug)?.is_empty() {
            continue;
        }
        ensure!(!stale(store, &p.id)?, "上游知识仍待复核，请先处理上游页面");
        ensure!(
            crate::knowledge::citation_for_page(store, &p, "依赖核验".into(), 100)?.is_some(),
            "上游知识已失效，请先修复其依据"
        );
        if !out.iter().any(|b: &Basis| b.page_id == p.id) {
            out.push(Basis {
                page_id: p.id.clone(),
                hash: basis(store, &p)?,
            });
        }
    }
    ensure!(out.len() <= 8, "知识依赖超过 8 页，请拆分产物");
    Ok(out)
}

/// 派生物专用：上游无引用依据（自由主题/用户粘贴文本页）时允许降级为
/// 不建依赖边，仅靠 `based_on` 字段保留追溯；但上游失效/归档/待复核
/// 仍然拒绝。事故 2026-11-02：无来源「存为主题」页被 capture 的引用
/// 核验拒收，派生物永远建不成，而引用契约（keeps_free_notes_unattributed）
/// 不允许从引用侧放行 —— 对称的解法在派生侧：无依据 ≠ 失效，只是
/// 派生物自身也降为无核验依据（它本来就带 generation provenance + 用户审阅）。
pub(crate) fn capture_for_derivative(store: &Store, slug: &str) -> Result<Vec<Basis>> {
    let p = store.get_wiki_page(slug)?.context("上游知识页不存在")?;
    ensure!(p.kind != "work_item", "任务过程不能作为知识依据");
    if !store.source_history(slug)?.is_empty() {
        return Ok(Vec::new());
    }
    ensure!(!stale(store, &p.id)?, "上游知识仍待复核，请先处理上游页面");
    ensure!(
        p.status != "archived" && p.opinion.as_deref() != Some("reject"),
        "上游页已归档或被否定，不能创建派生产物"
    );
    // 只有失效类原因（来源不可用/过期）才拒绝；纯粹无来源则降级。
    match crate::knowledge::citation_for_page(store, &p, "依赖核验".into(), 100)? {
        Some(_) => Ok(vec![Basis {
            page_id: p.id.clone(),
            hash: basis(store, &p)?,
        }]),
        None => {
            let attributable = !p.source_event_ids.is_empty()
                || p.source_url.is_some()
                || !store.page_source_snapshots(slug)?.is_empty();
            if attributable {
                // 有来源但被判定不可引用（快照过期/事件不可记录等）＝真失效。
                anyhow::bail!("上游知识已失效，请先修复其依据");
            }
            Ok(Vec::new())
        }
    }
}

pub(crate) fn validate(store: &Store, bases: &[Basis]) -> Result<()> {
    for b in bases {
        let p = page_by_id(store, &b.page_id)?;
        ensure!(
            b.hash == basis(store, &p)? && !stale(store, &p.id)?,
            "上游知识已变化，请重新检查更新"
        );
        ensure!(
            crate::knowledge::citation_for_page(store, &p, "依赖核验".into(), 100)?.is_some(),
            "上游知识依据已失效，请先处理上游页面"
        );
    }
    Ok(())
}

pub(crate) fn bind(store: &Store, page_id: &str, bases: &[Basis]) -> Result<()> {
    validate(store, bases)?;
    for b in bases {
        let cycle:bool=store.connection.query_row("WITH RECURSIVE parents(id) AS (SELECT ?1 UNION SELECT d.upstream_id FROM knowledge_dependencies d JOIN parents p ON d.page_id=p.id) SELECT EXISTS(SELECT 1 FROM parents WHERE id=?2)",params![b.page_id,page_id],|r|r.get(0))?;
        ensure!(!cycle, "知识依赖不能形成循环");
        store.connection.execute("INSERT INTO knowledge_dependencies(page_id,upstream_id,basis,basis_epoch) VALUES(?1,?2,?3,(SELECT knowledge_epoch FROM wiki_pages WHERE id=?2)) ON CONFLICT(page_id,upstream_id) DO UPDATE SET basis=excluded.basis,basis_epoch=excluded.basis_epoch",params![page_id,b.page_id,b.hash])?;
    }
    Ok(())
}

/// Supplies current upstream prose and conditions, never merely its raw sources.
pub(crate) fn context(store: &Store, page: &WikiPage) -> Result<(Vec<Basis>, String)> {
    let mut slugs = Vec::new();
    let mut text = String::new();
    for (id, _) in edges(store, &page.id)? {
        let p = page_by_id(store, &id)?;
        let m = store.knowledge_metadata(&p.slug)?;
        text.push_str(&store.render_supplement_instruction(
            "upstream",
            &[
                ("title", p.title.clone()),
                ("body", p.content_md.clone()),
                ("conditions", m.applicable_when),
            ],
        )?);
        slugs.push(p.slug);
    }
    ensure!(
        text.chars().count() <= 12000,
        "上游知识超出审阅容量，请拆分产物"
    );
    Ok((capture(store, &slugs)?, text))
}
