//! 目标步执行工作区（清单与沉淀产出物/草稿），由用户显式维护。
//!
//! 持久化依托既有的 `wiki_pages` 表（`kind='work_item'`, `area='process'`,
//! `slug='work-item/goal-{goal_id}'`, `content_type='goal_workspace:{goal_id}'`,
//! `human_edited_at` 非空）：
//! - 天然避开 AI 自动消化覆盖、知识检索与引用依赖；
//! - 自动纳入既有 `wiki_pages` 增量同步与快照，无需新增同步表；
//! - 惰性建页：仅在首次写入清单或产出物时创建页面。

use super::Store;
use anyhow::{Context, Result, ensure};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const MAX_CHECKLIST_ITEMS: usize = 50;
const MAX_CHECKLIST_TEXT_CHARS: usize = 300;
const MAX_DELIVERABLES: usize = 30;
const MAX_DELIVERABLE_TITLE_CHARS: usize = 120;
const MAX_DELIVERABLE_CONTENT_CHARS: usize = 20_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GoalChecklistItem {
    pub id: String,
    pub text: String,
    pub done: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GoalDeliverable {
    pub id: String,
    pub title: String,
    pub content: String,
    #[serde(default)]
    pub source_message_id: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct GoalWorkspace {
    #[serde(default)]
    pub checklist: Vec<GoalChecklistItem>,
    #[serde(default)]
    pub deliverables: Vec<GoalDeliverable>,
}

fn workspace_page_id(goal_id: &str) -> String {
    format!("goal-workspace-{goal_id}")
}

fn workspace_slug(goal_id: &str) -> String {
    format!("work-item/goal-{goal_id}")
}

fn workspace_content_type(goal_id: &str) -> String {
    format!("goal_workspace:{goal_id}")
}

impl Store {
    /// 读取目标执行工作区（无记录时返回空工作区，不产生写入）。
    pub fn get_goal_workspace(&self, goal_id: &str) -> Result<GoalWorkspace> {
        let slug = workspace_slug(goal_id);
        let Some(page) = self.get_wiki_page(&slug)? else {
            return Ok(GoalWorkspace::default());
        };
        if page.content_md.trim().is_empty() {
            return Ok(GoalWorkspace::default());
        }
        serde_json::from_str(&page.content_md).context("目标工作区数据格式异常")
    }

    fn save_goal_workspace_in_tx(
        &self,
        goal_id: &str,
        goal_title: &str,
        workspace: &GoalWorkspace,
    ) -> Result<()> {
        let page_id = workspace_page_id(goal_id);
        let slug = workspace_slug(goal_id);
        let content_type = workspace_content_type(goal_id);
        let now = chrono::Utc::now().to_rfc3339();
        let json = serde_json::to_string(workspace)?;
        let title = format!("[目标工作区] {goal_title}");

        if let Some(existing) = self.get_wiki_page(&slug)? {
            ensure!(
                existing.kind == "work_item",
                "goal_workspace_identity_conflict"
            );
            self.connection.execute(
                "UPDATE wiki_pages
                 SET title=?2, content_md=?3, updated_at=?4, last_seen_at=?4,
                     human_edited_at=?4, area='process', content_type=?5, status='active'
                 WHERE id=?1",
                params![existing.id, title, json, now, content_type],
            )?;
            self.sync_record_wiki_page(&existing.id, false)?;
        } else {
            self.connection.execute(
                "INSERT INTO wiki_pages(
                    id, slug, kind, title, summary, content_md, tags,
                    source_event_ids, evidence_count, first_seen_at, last_seen_at,
                    status, created_at, updated_at, area, content_type, human_edited_at
                 ) VALUES(
                    ?1, ?2, 'work_item', ?3, '', ?4, '[]',
                    '[]', 0, ?5, ?5,
                    'active', ?5, ?5, 'process', ?6, ?5
                 )",
                params![page_id, slug, title, json, now, content_type],
            )?;
            self.sync_record_wiki_page(&page_id, false)?;
        }
        Ok(())
    }

    fn mutate_goal_workspace(
        &self,
        goal_id: &str,
        mutator: impl FnOnce(&mut GoalWorkspace) -> Result<()>,
    ) -> Result<GoalWorkspace> {
        let tx = self.begin_write_transaction()?;
        let goal = self.get_goal(goal_id)?.context("目标不存在")?;
        let mut workspace = self.get_goal_workspace(goal_id)?;
        mutator(&mut workspace)?;
        self.save_goal_workspace_in_tx(goal_id, &goal.content, &workspace)?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(workspace)
    }

    /// 批量追加执行清单项（单条与从 AI 回复拆入共用）。
    pub fn add_goal_checklist_items(
        &self,
        goal_id: &str,
        texts: &[String],
    ) -> Result<GoalWorkspace> {
        let cleaned: Vec<String> = texts
            .iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        ensure!(!cleaned.is_empty(), "执行项内容不能为空");
        for text in &cleaned {
            ensure!(
                text.chars().count() <= MAX_CHECKLIST_TEXT_CHARS,
                "单条执行项最多 {MAX_CHECKLIST_TEXT_CHARS} 字"
            );
        }
        self.mutate_goal_workspace(goal_id, |ws| {
            ensure!(
                ws.checklist.len() + cleaned.len() <= MAX_CHECKLIST_ITEMS,
                "单步执行清单最多 {MAX_CHECKLIST_ITEMS} 项"
            );
            let now = chrono::Utc::now().to_rfc3339();
            for text in cleaned {
                ws.checklist.push(GoalChecklistItem {
                    id: Uuid::new_v4().to_string(),
                    text,
                    done: false,
                    created_at: now.clone(),
                });
            }
            Ok(())
        })
    }

    /// 切换清单项完成态。
    pub fn toggle_goal_checklist_item(
        &self,
        goal_id: &str,
        item_id: &str,
        done: bool,
    ) -> Result<GoalWorkspace> {
        self.mutate_goal_workspace(goal_id, |ws| {
            let item = ws
                .checklist
                .iter_mut()
                .find(|item| item.id == item_id)
                .context("未找到该执行项")?;
            item.done = done;
            Ok(())
        })
    }

    /// 修改清单项文案。
    pub fn update_goal_checklist_item(
        &self,
        goal_id: &str,
        item_id: &str,
        text: &str,
    ) -> Result<GoalWorkspace> {
        let trimmed = text.trim();
        ensure!(!trimmed.is_empty(), "执行项内容不能为空");
        ensure!(
            trimmed.chars().count() <= MAX_CHECKLIST_TEXT_CHARS,
            "单条执行项最多 {MAX_CHECKLIST_TEXT_CHARS} 字"
        );
        self.mutate_goal_workspace(goal_id, |ws| {
            let item = ws
                .checklist
                .iter_mut()
                .find(|item| item.id == item_id)
                .context("未找到该执行项")?;
            item.text = trimmed.to_string();
            Ok(())
        })
    }

    /// 删除清单项。
    pub fn delete_goal_checklist_item(
        &self,
        goal_id: &str,
        item_id: &str,
    ) -> Result<GoalWorkspace> {
        self.mutate_goal_workspace(goal_id, |ws| {
            let before = ws.checklist.len();
            ws.checklist.retain(|item| item.id != item_id);
            ensure!(ws.checklist.len() < before, "未找到该执行项");
            Ok(())
        })
    }

    /// 新建或更新工作区沉淀产出物/草稿。
    pub fn save_goal_deliverable(
        &self,
        goal_id: &str,
        deliverable_id: Option<&str>,
        title: &str,
        content: &str,
        source_message_id: Option<&str>,
    ) -> Result<GoalWorkspace> {
        let title = title.trim();
        let content = content.trim();
        ensure!(!title.is_empty(), "产出物标题不能为空");
        ensure!(
            title.chars().count() <= MAX_DELIVERABLE_TITLE_CHARS,
            "标题最多 {MAX_DELIVERABLE_TITLE_CHARS} 字"
        );
        ensure!(!content.is_empty(), "产出物内容不能为空");
        ensure!(
            content.chars().count() <= MAX_DELIVERABLE_CONTENT_CHARS,
            "单条产出物最多 {MAX_DELIVERABLE_CONTENT_CHARS} 字"
        );
        let now = chrono::Utc::now().to_rfc3339();
        self.mutate_goal_workspace(goal_id, |ws| {
            if let Some(id) = deliverable_id {
                let existing = ws
                    .deliverables
                    .iter_mut()
                    .find(|d| d.id == id)
                    .context("未找到该产出物")?;
                existing.title = title.to_string();
                existing.content = content.to_string();
                existing.updated_at = now;
            } else {
                ensure!(
                    ws.deliverables.len() < MAX_DELIVERABLES,
                    "单步沉淀产出物最多 {MAX_DELIVERABLES} 份"
                );
                ws.deliverables.insert(
                    0,
                    GoalDeliverable {
                        id: Uuid::new_v4().to_string(),
                        title: title.to_string(),
                        content: content.to_string(),
                        source_message_id: source_message_id
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        updated_at: now,
                    },
                );
            }
            Ok(())
        })
    }

    /// 删除工作区产出物/草稿。
    pub fn delete_goal_deliverable(
        &self,
        goal_id: &str,
        deliverable_id: &str,
    ) -> Result<GoalWorkspace> {
        self.mutate_goal_workspace(goal_id, |ws| {
            let before = ws.deliverables.len();
            ws.deliverables.retain(|d| d.id != deliverable_id);
            ensure!(ws.deliverables.len() < before, "未找到该产出物");
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::GoalPhase;

    fn temp_store() -> Store {
        Store::open(
            &std::env::temp_dir().join(format!("goal-workspace-{}.db", Uuid::new_v4())),
        )
        .unwrap()
    }

    #[test]
    fn workspace_is_lazy_and_isolated_from_knowledge_and_todo_queries() {
        let store = temp_store();
        let goal = store
            .create_goal("上线并完成首次精准触达", GoalPhase::Near)
            .unwrap();

        // 未写入前惰性返回空，不产生 wiki_pages 行。
        let empty = store.get_goal_workspace(&goal.id).unwrap();
        assert!(empty.checklist.is_empty());
        assert!(empty.deliverables.is_empty());
        assert!(
            store
                .get_wiki_page(&workspace_slug(&goal.id))
                .unwrap()
                .is_none()
        );

        // 添加清单项与产出物。
        let ws = store
            .add_goal_checklist_items(&goal.id, &["上架闲鱼".into(), "发笔记".into()])
            .unwrap();
        assert_eq!(ws.checklist.len(), 2);
        let item_id = ws.checklist[0].id.clone();

        let ws = store
            .toggle_goal_checklist_item(&goal.id, &item_id, true)
            .unwrap();
        assert!(ws.checklist[0].done);

        let ws = store
            .save_goal_deliverable(
                &goal.id,
                None,
                "闲鱼上架文案",
                "标题 + 9.9元 SOP",
                Some("msg-1"),
            )
            .unwrap();
        assert_eq!(ws.deliverables.len(), 1);
        let deliv_id = ws.deliverables[0].id.clone();

        // 更新产出物保持 id 与 source_message_id。
        let ws = store
            .save_goal_deliverable(&goal.id, Some(&deliv_id), "闲鱼终稿", "新版正文", None)
            .unwrap();
        assert_eq!(ws.deliverables[0].title, "闲鱼终稿");
        assert_eq!(ws.deliverables[0].content, "新版正文");
        assert_eq!(ws.deliverables[0].source_message_id.as_deref(), Some("msg-1"));

        // 既不进普通知识列表，也不混进待办 work_item 列表。
        assert!(store.list_wiki_pages(None, None).unwrap().is_empty());
        assert!(
            store
                .list_wiki_pages(Some("work_item"), None)
                .unwrap()
                .is_empty()
        );

        let page = store
            .get_wiki_page(&workspace_slug(&goal.id))
            .unwrap()
            .unwrap();
        assert_eq!(page.kind, "work_item");
        assert_eq!(page.area, "process");
        assert!(page.human_edited_at.is_some());
        assert!(!crate::knowledge::select::participating(&page));
        assert!(!crate::wiki::validate_digest_kind(&page.kind));

        // 重置目标工作区时一并清理。
        store.clear_goal_workspace_data().unwrap();
        assert!(
            store
                .get_wiki_page(&workspace_slug(&goal.id))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn goal_mentor_context_includes_workspace_progress_and_deliverables() {
        use crate::ai::memory::MemoryProvider;

        let store = temp_store();
        let goal = store
            .create_goal("上线并完成首次精准触达", GoalPhase::Near)
            .unwrap();
        let conv_id = store
            .create_goal_chat_conversation(&goal.id, "[目标] 测试")
            .unwrap();
        let ws = store
            .add_goal_checklist_items(&goal.id, &["上架闲鱼".into(), "发布笔记".into()])
            .unwrap();
        store
            .toggle_goal_checklist_item(&goal.id, &ws.checklist[0].id, true)
            .unwrap();
        store
            .save_goal_deliverable(&goal.id, None, "闲鱼文案", "首单 9.9 元试水", None)
            .unwrap();

        let context = crate::ai::memory::SimpleMemory::new(10)
            .prepare_context(&conv_id, &store)
            .unwrap();
        assert!(context.iter().any(|m| {
            m.content.contains("[goal_workspace checklist=1/2 deliverables=1]")
                && m.content.contains("[x] 上架闲鱼")
                && m.content.contains("[ ] 发布笔记")
                && m.content.contains("[draft:闲鱼文案]")
        }));
    }
}
