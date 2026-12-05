//! 知识库页面 FRB 门面。

use super::*;

/// 页面列表元数据 DTO（列表/sidebar 专用，无正文）。
/// 字段面与 WikiPageMeta 一致；明细页走 get_wiki_page。
#[derive(Clone, Debug)]
pub struct WikiPageMetaDto {
    pub id: String,
    pub slug: String,
    pub kind: String,
    pub title: String,
    pub summary: String,
    pub tags: Vec<String>,
    pub evidence_count: i64,
    pub first_seen_at: String,
    pub last_seen_at: String,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
    pub source_url: Option<String>,
    pub area: String,
    /// 孵化定论：NULL=孵化中（source/note 待定论）；endorse/reject 已定。
    pub opinion: Option<String>,
}

/// Canonical tag vocabulary entry used by topic/tag autocomplete.
#[derive(Clone, Debug)]
pub struct WikiTagDto {
    pub name: String,
    pub usage_count: i64,
}

#[derive(Clone, Debug)]
pub struct WikiKindCountDto {
    pub kind: String,
    pub count: i64,
}

/// 知识库规模统计 DTO（供首页图表展示，无正文传输）。
#[derive(Clone, Debug)]
pub struct WikiLibraryStatsDto {
    pub active_pages: i64,
    pub imported_pages: i64,
    pub insight_pages: i64,
    pub network_pages: i64,
    pub derivative_pages: i64,
    pub archived_pages: i64,
    pub incubating_pages: i64,
    pub total_chars: i64,
    pub kind_counts: Vec<WikiKindCountDto>,
}

impl From<crate::storage::WikiKindCount> for WikiKindCountDto {
    fn from(item: crate::storage::WikiKindCount) -> Self {
        Self {
            kind: item.kind,
            count: item.count,
        }
    }
}

impl From<crate::storage::WikiLibraryStats> for WikiLibraryStatsDto {
    fn from(stats: crate::storage::WikiLibraryStats) -> Self {
        Self {
            active_pages: stats.active_pages,
            imported_pages: stats.imported_pages,
            insight_pages: stats.insight_pages,
            network_pages: stats.network_pages,
            derivative_pages: stats.derivative_pages,
            archived_pages: stats.archived_pages,
            incubating_pages: stats.incubating_pages,
            total_chars: stats.total_chars,
            kind_counts: stats.kind_counts.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<crate::storage::WikiTag> for WikiTagDto {
    fn from(tag: crate::storage::WikiTag) -> Self {
        Self {
            name: tag.name,
            usage_count: tag.usage_count,
        }
    }
}

impl From<crate::storage::WikiPageMeta> for WikiPageMetaDto {
    fn from(m: crate::storage::WikiPageMeta) -> Self {
        Self {
            id: m.id,
            slug: m.slug,
            kind: m.kind,
            title: m.title,
            summary: m.summary,
            tags: m.tags,
            evidence_count: m.evidence_count,
            first_seen_at: m.first_seen_at,
            last_seen_at: m.last_seen_at,
            status: m.status,
            created_at: m.created_at,
            updated_at: m.updated_at,
            source_url: m.source_url,
            area: m.area,
            opinion: m.opinion,
        }
    }
}

/// Wiki page data transfer object for Flutter（知识库浏览）
#[derive(Clone, Debug)]
pub struct WikiPageDto {
    pub id: String,
    pub slug: String,
    pub kind: String,
    pub title: String,
    pub summary: String,
    pub content_md: String,
    pub tags: Vec<String>,
    pub source_event_ids: Vec<String>,
    pub evidence_count: i64,
    pub first_seen_at: String,
    pub last_seen_at: String,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
    pub source_url: Option<String>,
    /// 来源/用途分区：imported（素材库）/ network（人物项目）/ insight（知识沉淀）/ derivative（派生产物）
    pub area: String,
    /// 派生产物指向的原页面 slug（仅 derivative 有值）
    pub based_on: Option<String>,
    /// 派生产物的加工类型（总结/提炼观点/抖音文案…，仅 derivative 有值）
    pub content_type: Option<String>,
    /// 最近一次人工编辑正文的时间（非空 ⇔ 该页由人工持有，digest 不整篇覆盖）
    pub human_edited_at: Option<String>,
    /// 素材页观点评价：Some("endorse")/Some("reject")/None=未表态（缺省认可）
    pub opinion: Option<String>,
}

impl WikiPageDto {
    /// 出站统一收口：正文里的图片占位符解析为本机绝对路径（含 wiki_assets
    /// 自愈落盘）。存储态永远是占位符，只有 DTO 这一层带本机路径。
    /// Rust 内部装配用，不进 Flutter 桥（Store 不参与 FRB 类型面）。
    #[flutter_rust_bridge::frb(ignore)]
    pub fn serve(store: &Store, p: crate::storage::WikiPage) -> Self {
        let mut dto = Self::from(p);
        dto.content_md =
            crate::storage::wiki_images::resolve_wiki_image_refs(store, &dto.content_md);
        dto
    }
}

impl From<crate::storage::WikiPage> for WikiPageDto {
    fn from(p: crate::storage::WikiPage) -> Self {
        Self {
            id: p.id,
            slug: p.slug,
            kind: p.kind,
            title: p.title,
            summary: p.summary,
            content_md: p.content_md,
            tags: p.tags,
            source_event_ids: p.source_event_ids,
            evidence_count: p.evidence_count,
            first_seen_at: p.first_seen_at,
            last_seen_at: p.last_seen_at,
            status: p.status,
            created_at: p.created_at,
            updated_at: p.updated_at,
            source_url: p.source_url,
            area: p.area,
            based_on: p.based_on,
            content_type: p.content_type,
            human_edited_at: p.human_edited_at,
            opinion: p.opinion,
        }
    }
}

/// List wiki pages（主列表）。kind/area 均为 None 时列出全部（不含派生产物）。
/// area：imported（素材库）/ network（人物项目）/ insight（知识沉淀）。
pub fn list_wiki_pages(kind: Option<String>, area: Option<String>) -> Result<Vec<WikiPageDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let pages = store.list_wiki_pages(kind.as_deref(), area.as_deref())?;
    Ok(pages
        .into_iter()
        .map(|p| WikiPageDto::serve(&store, p))
        .collect())
}

/// 页面列表元数据（sidebar/列表专用）：无 content_md、无图片解析、SQL 级有界。
/// 语义装饰（AI 提炼 kind 排除、slug 前缀、archived）在 Dart 侧
/// `_isSidebarVisiblePage`——单一真源不过双写。明细按 slug 单页读。
pub fn list_wiki_page_metas(limit: Option<i64>) -> Result<Vec<WikiPageMetaDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let limit = limit.unwrap_or(500).clamp(1, 2000);
    store
        .list_wiki_page_metas(limit)
        .map(|rows| rows.into_iter().map(Into::into).collect())
}

/// 列出已归档知识页元数据（独立 SQL 查询，不受主列表 500 条限制；排除已拒绝负知识与派生页）。
pub fn list_archived_wiki_pages(
    query: Option<String>,
    offset: Option<i64>,
    limit: Option<i64>,
) -> Result<Vec<WikiPageMetaDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let pages = store.list_archived_wiki_pages(
        query.as_deref(),
        offset.unwrap_or(0),
        limit.unwrap_or(100),
    )?;
    Ok(pages.into_iter().map(Into::into).collect())
}

/// List the canonical tag vocabulary. Unlike page metadata this is not bounded
/// by the recent-page sidebar window.
pub fn list_wiki_tags() -> Result<Vec<WikiTagDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    store
        .list_wiki_tags()
        .map(|rows| rows.into_iter().map(Into::into).collect())
}

/// 获取知识库规模统计（按分区/状态/类型聚合，供首页图表展示）。
pub fn get_wiki_library_stats() -> Result<WikiLibraryStatsDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    store.wiki_library_stats().map(Into::into)
}

/// 某页的派生产物列表（AI 加工成果，挂在该页详情下，不进主列表）。
pub fn list_wiki_page_derivatives(slug: String) -> Result<Vec<WikiPageDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let pages = store.list_derivatives(&slug)?;
    Ok(pages
        .into_iter()
        .map(|p| WikiPageDto::serve(&store, p))
        .collect())
}

/// 直接把一段内容保存为某知识页的派生产物（页内 AI 聊天「保存」按钮用，跳过 AI 草拟确认）。
pub fn create_wiki_derivative(
    based_on_slug: String,
    content_type: String,
    title: String,
    content_md: String,
) -> Result<WikiPageDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let page = store.create_derivative(
        &based_on_slug,
        &content_type,
        &title,
        &content_md,
        "由页内 AI 对话直接保存为派生产物",
    )?;
    Ok(WikiPageDto::serve(&store, page))
}

/// Get a single wiki page by slug
pub fn get_wiki_page(slug: String) -> Result<Option<WikiPageDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let page = store.get_wiki_page(&slug)?;
    Ok(page.map(|p| WikiPageDto::serve(&store, p)))
}

/// 更新知识页标签（应用内整理元数据用；传空数组即清空）。返回更新后的页面。
pub fn update_wiki_tags(slug: String, tags: Vec<String>) -> Result<WikiPageDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let page = store.update_wiki_tags(&slug, &tags)?;
    Ok(WikiPageDto::serve(&store, page))
}

/// 修改一张项目页关联的本地目录（目录搬家后在知识页纠正路径）。
/// 路径记进 `source_url`（file:// 规范形式）；新路径必须存在且是目录。返回更新后的页面。
pub fn update_project_path(slug: String, new_path: String) -> Result<WikiPageDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let page = store.update_project_path(&slug, &new_path)?;
    Ok(WikiPageDto::serve(&store, page))
}

/// 刷新一张目录导入的项目页：按 `source_url`（file://）重扫目录并整篇更新。
/// 目录不存在会直接报错（提示先改路径）。返回刷新后的页面。
pub fn refresh_project_page(slug: String) -> Result<WikiPageDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let page = crate::local_sources::refresh_project_page(&store, &slug)?;
    Ok(WikiPageDto::serve(&store, page))
}

/// 人类编辑保存一页正文（限可编辑 kind；素材页只读拒绝）。
/// 保存后 `human_edited_at` 置位：该页被 AI digest 视为人工持有，不再整篇覆盖。
/// `expected_updated_at`：乐观锁（§11 Q3）——传加载时的 updated_at（rfc3339），
/// 与当前不一致则报「编辑冲突」，拒绝静默覆盖编辑期间的后台写入；None 跳过校验。
pub fn save_wiki_page_content(
    slug: String,
    content_md: String,
    reason: String,
    expected_updated_at: Option<String>,
) -> Result<WikiPageDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let page = store.save_wiki_page_content(
        &slug,
        &content_md,
        &reason,
        expected_updated_at.as_deref(),
    )?;
    Ok(WikiPageDto::serve(&store, page))
}

/// 联系人知识页人工改名。绑定页面 ID 和展示时标题，避免改到重建页或覆盖并发改名。
pub fn rename_contact_page(
    slug: String,
    page_id: String,
    expected_title: String,
    title: String,
) -> Result<WikiPageDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let page = rename_contact_checked(&store, &slug, &page_id, &expected_title, &title)?;
    Ok(WikiPageDto::serve(&store, page))
}

fn rename_contact_checked(
    store: &Store,
    slug: &str,
    page_id: &str,
    expected_title: &str,
    title: &str,
) -> Result<crate::storage::WikiPage> {
    let tx = store.begin_write_transaction()?;
    let page = store.get_wiki_page(&slug)?.context("联系人页面不存在")?;
    anyhow::ensure!(page.kind == "person", "此入口仅用于联系人");
    anyhow::ensure!(
        page.id == page_id && page.title == expected_title,
        "联系人已变化，请重新打开后修改"
    );
    anyhow::ensure!(
        !title.trim().is_empty() && title.trim().chars().count() <= 200,
        "姓名须为 1–200 个字符"
    );
    let result = store.rename_wiki_page(&slug, &title, "[human] 在联系人知识页修改姓名")?;
    let page = store
        .get_wiki_page(&result.new_slug)?
        .context("改名后页面不存在")?;
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(page)
}

/// 素材页观点评价（仅 source/note）。opinion：Some("endorse")=认可 / Some("reject")=不认可 /
/// None=清空回未表态（读取按缺省认可处理）。不改变正文、不置位人工编辑保护。
pub fn set_wiki_opinion(slug: String, opinion: Option<String>) -> Result<WikiPageDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let page = store.set_wiki_opinion(&slug, opinion.as_deref())?;
    Ok(WikiPageDto::serve(&store, page))
}

/// 创建记事本（kind=memo 唯一建档入口；评审 3.3：无 migration，复用 wiki_pages）。
/// 标题重复时 slug 自动加后缀，与 unique_slug 同语义。
pub fn create_wiki_page(
    title: String,
    content_md: String,
    tags: Vec<String>,
) -> Result<WikiPageDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let page = store.create_wiki_page("memo", &title, &content_md, &tags)?;
    Ok(WikiPageDto::serve(&store, page))
}

/// 追加记事本正文（快记框唯一写入口；评审 3.1：必须单事务读-拼-写）。
pub fn append_wiki_page_content(
    slug: String,
    append_md: String,
    reason: String,
) -> Result<WikiPageDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let page = store.append_wiki_page_content(&slug, &append_md, &reason)?;
    Ok(WikiPageDto::serve(&store, page))
}

/// 删除 Wiki 页面（人工主题页；同步库内先捕获 deleted 变更再物理删除，
/// 对端迟到编辑会形成 `wiki_page_deleted` 冲突候选）。页面不存在时返回
/// false（幂等）。
pub fn delete_wiki_page(slug: String) -> Result<bool> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    store.delete_wiki_page(&slug)
}

/// 归档知识页：退隐出常规列表、AI 召回与依赖检查，保留正文与来源，可随时恢复。
pub fn archive_wiki_page(slug: String) -> Result<WikiPageDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let page = store.archive_wiki_page(&slug)?;
    Ok(WikiPageDto::serve(&store, page))
}

/// 取消归档并恢复知识页为活跃状态（负知识 `opinion='reject'` 禁止经此恢复）。
pub fn unarchive_wiki_page(slug: String) -> Result<WikiPageDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let page = store.unarchive_wiki_page(&slug)?;
    Ok(WikiPageDto::serve(&store, page))
}

/// 知识库 Markdown 导出结果。
#[derive(Clone, Debug)]
pub struct WikiExportResultDto {
    pub out_dir: String,
    pub exported: i64,
}

/// 把知识库页面导出为 Markdown（用户选定的目录）。与主列表同口径：
/// 不含派生产物与已归档/拒绝页；同名覆盖可重复执行。
pub fn export_wiki_markdown(out_dir: String) -> Result<WikiExportResultDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let exported = store.export_wiki_markdown(std::path::Path::new(&out_dir))? as i64;
    Ok(WikiExportResultDto { out_dir, exported })
}

/// 生成「知识引用式」补充材料文本。客户端把它作为用户消息内容提交
/// （配合 enqueue_chat_supplement / 常规输入流均可）；挂载时服务端只把
/// 每页展开为 AI 摘要 + 取回路径（get_wiki_page 工具按 slug 按需读全文），
/// 不再整包携带 content_md——2026-10-18 事故「预算前移」的挂载侧规范。
/// request 是用户对这批页面的真实要求（可为空）。
pub fn compose_page_reference_supplement(slugs: Vec<String>, request: String) -> Result<String> {
    for slug in &slugs {
        anyhow::ensure!(
            !slug.trim().is_empty()
                && slug
                    .chars()
                    .all(|c| !c.is_whitespace() && c != '(' && c != ')'),
            "页面标识含不支持字符：{slug}"
        );
    }
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    for slug in &slugs {
        store
            .get_wiki_page(slug)
            .with_context(|| format!("引用的页面不存在或已删除：{slug}"))?;
    }
    let mut lines: Vec<String> = slugs.iter().map(|s| format!("@wiki({s})")).collect();
    let request = request.trim();
    if !request.is_empty() {
        lines.push(String::new());
        lines.push(request.to_string());
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod contact_name_tests {
    use super::*;
    #[test]
    fn contact_rename_checks_identity_and_preserves_content() {
        let path = std::env::temp_dir().join(format!("contact-name-{}.db", uuid::Uuid::new_v4()));
        let store = Store::open(&path).unwrap();
        let draft = crate::storage::WikiPageDraft {
            slug: "person/contact".into(),
            kind: "person".into(),
            title: "联系人张三".into(),
            summary: "人物介绍".into(),
            content_md: "原有正文".into(),
            tags: vec![],
            source_event_ids: vec![],
            status: "active".into(),
            reason: "fixture".into(),
            source_url: None,
        };
        let old = store
            .upsert_wiki_page(&draft, crate::storage::ContentPolicy::Always)
            .unwrap()
            .page;
        for (id, expected, name) in [
            ("wrong", old.title.as_str(), "张三"),
            (old.id.as_str(), "旧姓名", "张三"),
            (old.id.as_str(), old.title.as_str(), "  "),
        ] {
            assert!(rename_contact_checked(&store, &old.slug, id, expected, name).is_err());
            assert_eq!(
                store.get_wiki_page(&old.slug).unwrap().unwrap().title,
                old.title
            );
        }
        let new = rename_contact_checked(&store, &old.slug, &old.id, &old.title, " 张三 ").unwrap();
        assert_eq!(new.title, "张三");
        assert_eq!(new.id, old.id);
        assert_eq!(new.content_md, old.content_md);
        assert!(store.get_wiki_page(&old.slug).unwrap().is_none());
        assert!(rename_contact_checked(&store, &old.slug, &old.id, &old.title, "张四").is_err());
        let memo = store.create_wiki_page("memo", "记事", "内容", &[]).unwrap();
        assert!(rename_contact_checked(&store, &memo.slug, &memo.id, &memo.title, "新名").is_err());
    }
}
