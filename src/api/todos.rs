//! 个人待办 FRB 门面。

use super::WikiPageDto;
use crate::storage::Store;
use anyhow::Result;

// ── 个人待办（todo） ──────────────────────────────────────────────────

/// 待办 DTO
#[derive(Clone, Debug)]
pub struct TodoDto {
    pub id: String,
    pub title: String,
    pub status: String,
    pub priority: String,
    pub due_at: Option<String>,
    /// 是否为提醒类待办（到期弹窗/通知）
    pub reminder: bool,
    pub related_event_id: Option<String>,
    pub related_wiki_slug: Option<String>,
    pub discussion_page_id: Option<String>,
    pub note: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<crate::storage::Todo> for TodoDto {
    fn from(t: crate::storage::Todo) -> Self {
        Self {
            id: t.id,
            title: t.title,
            status: t.status.as_str().to_string(),
            priority: t.priority,
            due_at: t.due_at,
            reminder: t.reminder,
            related_event_id: t.related_event_id,
            related_wiki_slug: t.related_wiki_slug,
            discussion_page_id: t.discussion_page_id,
            note: t.note,
            created_at: t.created_at,
            updated_at: t.updated_at,
        }
    }
}

/// 列出待办（status 过滤：open/done/archived；None 时列出 open+done）
pub fn list_todos(status: Option<String>) -> Result<Vec<TodoDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let todos = store.list_todos(status.as_deref())?;
    Ok(todos.into_iter().map(TodoDto::from).collect())
}

/// 新建待办（用户手动创建，直接生效）
pub fn create_todo(
    title: String,
    due_at: Option<String>,
    priority: Option<String>,
    related_wiki_slug: Option<String>,
    note: Option<String>,
    reminder: bool,
) -> Result<TodoDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    if title.trim().is_empty() {
        anyhow::bail!(crate::user_error::UserError::required("title"));
    }
    let t = store.create_todo(
        title.trim(),
        priority.as_deref().unwrap_or("normal"),
        due_at.as_deref(),
        None,
        related_wiki_slug.as_deref(),
        note.as_deref(),
        reminder,
    )?;
    Ok(TodoDto::from(t))
}

/// 更新待办状态（open/done/archived）
pub fn update_todo_status(id: String, status: String) -> Result<()> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    store.update_todo_status(&id, crate::storage::TodoStatus::parse(&status))
}

/// Open a dedicated task discussion, independently of reference knowledge.
pub fn open_todo_work_item(id: String) -> Result<WikiPageDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    Ok(WikiPageDto::serve(&store, store.open_todo_discussion(&id)?))
}

pub fn get_discussion_todo(page_id: String) -> Result<Option<TodoDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    Ok(store.todo_for_discussion(&page_id)?.map(TodoDto::from))
}

pub fn record_todo_result(
    id: String,
    text: String,
    idempotency_key: String,
    corrects_event_id: Option<String>,
) -> Result<String> {
    let config = crate::config::AppConfig::load()?;
    Store::open(&config.database_path)?.record_todo_result(
        &id,
        &text,
        &idempotency_key,
        corrects_event_id.as_deref(),
    )
}

pub fn get_todo_results(id: String) -> Result<String> {
    let config = crate::config::AppConfig::load()?;
    Ok(Store::open(&config.database_path)?
        .todo_results(&id)?
        .to_string())
}

/// 更新待办的可编辑字段（标题 / 补充 / 优先级 / 截止时间）。
/// reminder 为 true 且 due_at 仍指向过去时拒绝（提示重新设一个未来时间），
/// 否则 `due_at<=now` 会让弹出在保存下一拍立刻响起（评审 3.2）。
pub fn set_todo_reminder(id: String, reminder: bool) -> Result<()> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    store.set_todo_reminder(&id, reminder)
}

/// 更新待办的可编辑字段（标题 / 补充 / 优先级 / 截止时间）。
/// 可选字段传 None 表示清除（如结束拖延、去掉截止时间）。
pub fn update_todo(
    id: String,
    title: String,
    note: Option<String>,
    priority: Option<String>,
    due_at: Option<String>,
) -> Result<()> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    store.update_todo(
        &id,
        &title,
        note.as_deref(),
        priority.as_deref(),
        due_at.as_deref(),
    )
}

/// 到期应弹的提醒（本机未触发过的）。
#[derive(Clone, Debug)]
pub struct DueReminderDto {
    pub todo_id: String,
    pub title: String,
    pub due_at: String,
}

/// 轮询到期提醒（每 5s 后台 tick 调用；本机去重，多设备各弹各的）。
/// 幂等：先记录 fire 再弹出；两步之间退出最多重弹一次。
pub fn pop_due_reminders(device_id: String) -> Result<Vec<DueReminderDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let now = chrono::Utc::now().to_rfc3339();
    let due = store.due_reminders(&now, &device_id)?;
    for d in &due {
        store.record_reminder_fire(&d.todo_id, &device_id)?;
    }
    Ok(due
        .into_iter()
        .map(|d| DueReminderDto {
            todo_id: d.todo_id,
            title: d.title,
            due_at: d.due_at,
        })
        .collect())
}

/// 确认提醒：完成待办并清除本机触发记录（同事务）。
pub fn confirm_reminder(todo_id: String, device_id: String) -> Result<()> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    store.confirm_reminder(&todo_id, &device_id)
}

/// 推迟提醒（默认 +10 分钟）：同事务更新 due_at 并删 fire 行，否则永不重响。
pub fn snooze_reminder(todo_id: String, minutes: i64, device_id: String) -> Result<()> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    store.snooze_reminder(&todo_id, minutes, &device_id)?;
    Ok(())
}

/// 解析自然语言提醒时间（本地创建路径；评审 3.4：客户端回显确认后
/// 才落库，解析不出明确时间返回 None 让客户端回显「无法确定时间」）。
pub fn parse_reminder_time(text: String) -> Result<Option<String>> {
    Ok(crate::ai::reminder_parse::parse_reminder_time(
        &text,
        chrono::Local::now(),
    ))
}

/// 删除一条待办
pub fn delete_todo(id: String) -> Result<bool> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    store.delete_todo(&id)
}
