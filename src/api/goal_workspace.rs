//! 目标步执行工作区 FRB 门面（执行清单与沉淀产出物/草稿）。

use crate::storage::{
    Store,
    goal_workspace::{GoalChecklistItem, GoalDeliverable, GoalWorkspace},
};
use anyhow::Result;

fn store() -> Result<Store> {
    Store::open(&crate::config::AppConfig::load()?.database_path)
}

#[derive(Clone, Debug)]
pub struct GoalChecklistItemDto {
    pub id: String,
    pub text: String,
    pub done: bool,
    pub created_at: String,
}

impl From<GoalChecklistItem> for GoalChecklistItemDto {
    fn from(item: GoalChecklistItem) -> Self {
        Self {
            id: item.id,
            text: item.text,
            done: item.done,
            created_at: item.created_at,
        }
    }
}

#[derive(Clone, Debug)]
pub struct GoalDeliverableDto {
    pub id: String,
    pub title: String,
    pub content: String,
    pub source_message_id: Option<String>,
    pub updated_at: String,
}

impl From<GoalDeliverable> for GoalDeliverableDto {
    fn from(d: GoalDeliverable) -> Self {
        Self {
            id: d.id,
            title: d.title,
            content: d.content,
            source_message_id: d.source_message_id,
            updated_at: d.updated_at,
        }
    }
}

#[derive(Clone, Debug)]
pub struct GoalWorkspaceDto {
    pub checklist: Vec<GoalChecklistItemDto>,
    pub deliverables: Vec<GoalDeliverableDto>,
}

impl From<GoalWorkspace> for GoalWorkspaceDto {
    fn from(ws: GoalWorkspace) -> Self {
        Self {
            checklist: ws.checklist.into_iter().map(Into::into).collect(),
            deliverables: ws.deliverables.into_iter().map(Into::into).collect(),
        }
    }
}

pub fn get_goal_workspace(goal_id: String) -> Result<GoalWorkspaceDto> {
    Ok(store()?.get_goal_workspace(&goal_id)?.into())
}

pub fn add_goal_checklist_items(
    goal_id: String,
    texts: Vec<String>,
) -> Result<GoalWorkspaceDto> {
    Ok(store()?
        .add_goal_checklist_items(&goal_id, &texts)?
        .into())
}

pub fn toggle_goal_checklist_item(
    goal_id: String,
    item_id: String,
    done: bool,
) -> Result<GoalWorkspaceDto> {
    Ok(store()?
        .toggle_goal_checklist_item(&goal_id, &item_id, done)?
        .into())
}

pub fn update_goal_checklist_item(
    goal_id: String,
    item_id: String,
    text: String,
) -> Result<GoalWorkspaceDto> {
    Ok(store()?
        .update_goal_checklist_item(&goal_id, &item_id, &text)?
        .into())
}

pub fn delete_goal_checklist_item(
    goal_id: String,
    item_id: String,
) -> Result<GoalWorkspaceDto> {
    Ok(store()?
        .delete_goal_checklist_item(&goal_id, &item_id)?
        .into())
}

pub fn save_goal_deliverable(
    goal_id: String,
    deliverable_id: Option<String>,
    title: String,
    content: String,
    source_message_id: Option<String>,
) -> Result<GoalWorkspaceDto> {
    Ok(store()?
        .save_goal_deliverable(
            &goal_id,
            deliverable_id.as_deref(),
            &title,
            &content,
            source_message_id.as_deref(),
        )?
        .into())
}

pub fn delete_goal_deliverable(
    goal_id: String,
    deliverable_id: String,
) -> Result<GoalWorkspaceDto> {
    Ok(store()?
        .delete_goal_deliverable(&goal_id, &deliverable_id)?
        .into())
}
