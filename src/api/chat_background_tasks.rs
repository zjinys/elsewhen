//! User-requested chat work only; system knowledge maintenance is not listed.
use crate::{knowledge::background_query, storage::Store};
use anyhow::Result;

#[derive(Clone, Debug)]
pub struct ChatBackgroundTaskDto {
    pub id: String,
    pub conversation_id: String,
    pub conversation_title: String,
    pub trigger_message_id: String,
    pub title: String,
    pub status: String,
    pub phase: String,
    pub progress_json: String,
    pub result_page_slug: Option<String>,
    pub result_message_id: Option<String>,
    pub error_text: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub unread: bool,
}

impl From<background_query::Task> for ChatBackgroundTaskDto {
    fn from(task: background_query::Task) -> Self {
        Self {
            id: task.id,
            conversation_id: task.conversation_id,
            conversation_title: task.conversation_title,
            trigger_message_id: task.trigger_message_id,
            title: task.title,
            status: task.status,
            phase: task.phase,
            progress_json: task.progress_json,
            result_page_slug: task.result_page_slug,
            result_message_id: task.result_message_id,
            error_text: task.error_text,
            created_at: task.created_at,
            started_at: task.started_at,
            finished_at: task.finished_at,
            unread: task.unread,
        }
    }
}

fn open_store() -> Result<Store> {
    Store::open(&crate::config::AppConfig::load()?.database_path)
}

pub fn list_chat_background_tasks() -> Result<Vec<ChatBackgroundTaskDto>> {
    Ok(background_query::list(&open_store()?)?
        .into_iter()
        .map(Into::into)
        .collect())
}

pub fn cancel_chat_background_task(task_id: String) -> Result<()> {
    background_query::cancel(&open_store()?, &task_id)
}

/// Acknowledging a result only clears its badge; it does not approve its content.
pub fn acknowledge_chat_background_task(task_id: String) -> Result<()> {
    background_query::acknowledge(&open_store()?, &task_id)
}

/// Requeue a failed, interrupted, or cancelled background task with a fresh knowledge discovery pass.
pub fn retry_chat_background_task(task_id: String) -> Result<()> {
    background_query::retry(&open_store()?, &task_id)
}
