//! 会话 / 消息 / token 用量 FRB 门面。

use super::*;

/// Conversation DTO for Flutter
#[derive(Clone, Debug)]
pub struct ConversationDto {
    pub id: String,
    pub title: Option<String>,
    pub tag: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub message_count: i32,
    pub last_message_preview: Option<String>,
    pub archived: bool,
    pub wiki_page_slug: Option<String>,
    /// 目标专属讨论会话绑定（goal_mentor）；None 为非目标会话
    pub goal_id: Option<String>,
}

/// Message DTO for Flutter
#[derive(Clone, Debug)]
pub struct MessageDto {
    pub id: String,
    pub conversation_id: String,
    pub parent_message_id: Option<String>,
    pub role: String,
    pub content: String,
    pub created_at: String,
    /// 展示配对：assistant 回复对应的输入消息 id（仅展示用）。
    pub input_message_id: Option<String>,
    /// 消息类型：chat / habit_nudge / habit_checkin。
    pub kind: String,
    /// 习惯问候去重锚：`<nudge_id>:<YYYY-MM-DD>`。
    pub message_ref: Option<String>,
}

#[derive(Clone, Debug)]
pub struct PendingActionDto {
    pub id: String,
    pub action: String,
    pub args_json: String,
    pub created_at: String,
    pub version: i64,
    pub approval_token: String,
    pub target_basis_json: String,
}

pub fn list_pending_actions(conversation_id: String) -> Result<Vec<PendingActionDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    Ok(store
        .list_chat_proposals(Some(&conversation_id), 0, 100)?
        .into_iter()
        .filter(|item| item.kind == "action")
        .map(|item| PendingActionDto {
            id: item.id,
            action: item.action,
            args_json: item.args_json,
            created_at: item.created_at,
            version: item.version,
            approval_token: item.approval_token,
            target_basis_json: item.target_basis_json,
        })
        .collect())
}

pub fn update_pending_action_args(
    conversation_id: String,
    action_id: String,
    expected_version: i64,
    approval_token: String,
    args_json: String,
) -> Result<bool> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    store.edit_chat_proposal(
        "action",
        &action_id,
        Some(&conversation_id),
        expected_version,
        &approval_token,
        &args_json,
    )?;
    Ok(true)
}

/// 从对话中的草稿预览单独保存一张知识页，不确认同会话的其他动作。
pub fn confirm_knowledge_draft(
    conversation_id: String,
    action_id: String,
    expected_version: i64,
    approval_token: String,
) -> Result<String> {
    resolve_knowledge_draft(
        &conversation_id,
        &action_id,
        expected_version,
        &approval_token,
        true,
    )
}

/// Refuse only the exact reviewed draft version, never other pending actions.
pub fn decline_knowledge_draft(
    conversation_id: String,
    action_id: String,
    expected_version: i64,
    approval_token: String,
) -> Result<()> {
    resolve_knowledge_draft(
        &conversation_id,
        &action_id,
        expected_version,
        &approval_token,
        false,
    )?;
    Ok(())
}

fn resolve_knowledge_draft(
    conversation_id: &str,
    action_id: &str,
    version: i64,
    token: &str,
    accept: bool,
) -> Result<String> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let action =
        if let Some(receipt) = store.chat_decision("action", action_id, Some(conversation_id))? {
            receipt.action
        } else {
            store
                .chat_proposal("action", action_id, Some(conversation_id))?
                .context("待确认草稿不存在")?
                .action
        };
    if action != "save_knowledge_draft" {
        anyhow::bail!("只能从此入口审阅知识页草稿");
    }
    let receipt = crate::ai::approval::resolve_chat_proposal(
        &store,
        "action",
        action_id,
        Some(conversation_id),
        version,
        token,
        if accept { "accept" } else { "reject" },
    )?;
    if !matches!(receipt.status.as_str(), "succeeded" | "declined") {
        anyhow::bail!("{}", receipt.result);
    }
    Ok(receipt.result)
}

/// Create a new conversation
pub fn create_conversation(title: Option<String>, tag: Option<String>) -> Result<ConversationDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;

    let title_ref = title.as_deref();
    let tag_ref = tag.as_deref();
    let id = store.create_conversation(title_ref, tag_ref)?;

    let conversation = store
        .get_conversation(&id)?
        .ok_or_else(|| anyhow::anyhow!("Conversation not found after creation"))?;

    Ok(ConversationDto {
        id: conversation.id,
        title: conversation.title,
        tag: conversation.tag,
        created_at: conversation.created_at,
        updated_at: conversation.updated_at,
        message_count: conversation.message_count,
        last_message_preview: conversation.last_message_preview,
        archived: conversation.archived,
        wiki_page_slug: conversation.wiki_page_slug,
        goal_id: conversation.goal_id,
    })
}

/// List all non-archived conversations
pub fn list_conversations() -> Result<Vec<ConversationDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;

    let conversations = store.list_conversations()?;

    Ok(conversations
        .into_iter()
        .map(|c| ConversationDto {
            id: c.id,
            title: c.title,
            tag: c.tag,
            created_at: c.created_at,
            updated_at: c.updated_at,
            message_count: c.message_count,
            last_message_preview: c.last_message_preview,
            archived: c.archived,
            wiki_page_slug: c.wiki_page_slug,
            goal_id: c.goal_id,
        })
        .collect())
}

/// List archived conversations
pub fn list_archived_conversations() -> Result<Vec<ConversationDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;

    let conversations = store.list_archived_conversations()?;

    Ok(conversations
        .into_iter()
        .map(|c| ConversationDto {
            id: c.id,
            title: c.title,
            tag: c.tag,
            created_at: c.created_at,
            updated_at: c.updated_at,
            message_count: c.message_count,
            last_message_preview: c.last_message_preview,
            archived: c.archived,
            wiki_page_slug: c.wiki_page_slug,
            goal_id: c.goal_id,
        })
        .collect())
}

/// Rename a conversation
pub fn rename_conversation(conversation_id: String, title: String) -> Result<()> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    store.rename_conversation(&conversation_id, &title)
}

/// Archive or unarchive a conversation
pub fn set_conversation_archived(conversation_id: String, archived: bool) -> Result<()> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    store.set_conversation_archived(&conversation_id, archived)
}

/// Delete an archived ordinary conversation.
pub fn delete_archived_conversation(conversation_id: String) -> Result<bool> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    store.delete_archived_conversation(&conversation_id)
}

/// Get a specific conversation
pub fn get_conversation(conversation_id: String) -> Result<Option<ConversationDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;

    if let Some(conversation) = store.get_conversation(&conversation_id)? {
        Ok(Some(ConversationDto {
            id: conversation.id,
            title: conversation.title,
            tag: conversation.tag,
            created_at: conversation.created_at,
            updated_at: conversation.updated_at,
            message_count: conversation.message_count,
            last_message_preview: conversation.last_message_preview,
            archived: conversation.archived,
            wiki_page_slug: conversation.wiki_page_slug,
            goal_id: conversation.goal_id,
        }))
    } else {
        Ok(None)
    }
}

/// Send a message in a conversation
pub fn send_message(
    conversation_id: String,
    role: String,
    content: String,
    parent_message_id: Option<String>,
) -> Result<MessageDto> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;

    let parent_ref = parent_message_id.as_deref();
    let message_id = store.send_message(&conversation_id, &role, &content, parent_ref)?;

    // 首条用户消息到达时自动生成对话标题，避免列表里一屏「新对话」
    if role == "user" {
        if let Some(title) = crate::storage::derive_conversation_title(&content) {
            let untitled = store
                .get_conversation(&conversation_id)?
                .and_then(|c| c.title)
                .map_or(true, |t| t.trim().is_empty());
            if untitled {
                store.rename_conversation(&conversation_id, &title)?;
            }
        }
    }

    let messages = store.list_messages(&conversation_id)?;
    let message = messages
        .into_iter()
        .find(|m| m.id == message_id)
        .ok_or_else(|| anyhow::anyhow!("Message not found after creation"))?;

    Ok(MessageDto {
        id: message.id,
        conversation_id: message.conversation_id,
        parent_message_id: message.parent_message_id,
        role: message.role,
        content: message.content,
        created_at: message.created_at,
        input_message_id: message.input_message_id,
        kind: message.kind,
        message_ref: message.message_ref,
    })
}

/// List messages in a conversation（展示序：回复锚定其输入，保证一问一答交错）
pub fn list_messages(conversation_id: String) -> Result<Vec<MessageDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;

    let messages = store.list_messages_for_display(&conversation_id)?;

    Ok(messages
        .into_iter()
        .map(|m| MessageDto {
            id: m.id,
            conversation_id: m.conversation_id,
            parent_message_id: m.parent_message_id,
            role: m.role,
            content: m.content,
            created_at: m.created_at,
            input_message_id: m.input_message_id,
            kind: m.kind,
            message_ref: m.message_ref,
        })
        .collect())
}

/// 读取某会话最后 N 条 chat 轮次（时间正序、内容完整，不含 nudge/
/// insight/brief 等非对话消息）。目标讨论承接展示用。
pub fn list_recent_chat_messages(conversation_id: String, limit: i64) -> Result<Vec<MessageDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;
    let limit = limit.clamp(1, 100) as usize;
    let messages = store.list_recent_chat_messages(&conversation_id, limit)?;
    Ok(messages
        .into_iter()
        .map(|m| MessageDto {
            id: m.id,
            conversation_id: m.conversation_id,
            parent_message_id: m.parent_message_id,
            role: m.role,
            content: m.content,
            created_at: m.created_at,
            input_message_id: m.input_message_id,
            kind: m.kind,
            message_ref: m.message_ref,
        })
        .collect())
}

/// Get child messages of a specific message (for branching conversations)
pub fn get_child_messages(parent_id: String) -> Result<Vec<MessageDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;

    let messages = store.get_child_messages(&parent_id)?;

    Ok(messages
        .into_iter()
        .map(|m| MessageDto {
            id: m.id,
            conversation_id: m.conversation_id,
            parent_message_id: m.parent_message_id,
            role: m.role,
            content: m.content,
            created_at: m.created_at,
            input_message_id: m.input_message_id,
            kind: m.kind,
            message_ref: m.message_ref,
        })
        .collect())
}

/// Get the message chain from root to a specific message
pub fn get_message_chain(message_id: String) -> Result<Vec<MessageDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;

    let messages = store.get_message_chain(&message_id)?;

    Ok(messages
        .into_iter()
        .map(|m| MessageDto {
            id: m.id,
            conversation_id: m.conversation_id,
            parent_message_id: m.parent_message_id,
            role: m.role,
            content: m.content,
            created_at: m.created_at,
            input_message_id: m.input_message_id,
            kind: m.kind,
            message_ref: m.message_ref,
        })
        .collect())
}

/// Generate AI reply for a conversation
pub fn generate_reply(
    conversation_id: String,
    provider_type: Option<String>,
) -> Result<String> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;

    let provider = match provider_type.as_deref().unwrap_or("openai_compatible") {
        "openai_compatible" => crate::ai::ProviderType::OpenAiCompatible,
        "ollama" => crate::ai::ProviderType::Ollama,
        _ => anyhow::bail!("Unsupported provider type"),
    };

    let conv_config = crate::ai::ConversationConfig {
        provider_type: provider,
        memory_type: crate::ai::MemoryType::SlidingWindow,
    };

    crate::ai::generate_conversation_reply(&conversation_id, &store, Some(conv_config))
}

/// Daily token usage DTO for Flutter（每日 token 使用统计）
#[derive(Clone, Debug)]
pub struct DailyTokenUsageDto {
    pub date: String,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub total_tokens: i64,
    pub call_count: i64,
}

/// 获取最近 N 天的每日 token 用量统计（含当天，日期倒序）
pub fn get_daily_token_usage(days: u32) -> Result<Vec<DailyTokenUsageDto>> {
    let config = crate::config::AppConfig::load()?;
    let store = Store::open(&config.database_path)?;

    let rows = store.daily_token_usage(days)?;
    Ok(rows
        .into_iter()
        .map(|d| DailyTokenUsageDto {
            date: d.date,
            prompt_tokens: d.prompt_tokens,
            completion_tokens: d.completion_tokens,
            total_tokens: d.total_tokens,
            call_count: d.call_count,
        })
        .collect())
}

/// Read-only, version-bound original evidence for an in-app history citation.
pub fn read_episodic_history(
    target_conversation_id: String,
    conversation_id: String,
    anchor_message_id: String,
    expected_source_version: String,
    start_char: u32,
) -> Result<String> {
    let store = Store::open(&crate::config::AppConfig::load()?.database_path)?;
    Ok(crate::ai::memory::episodic::read(&store,&target_conversation_id,&serde_json::json!({"conversation_id":conversation_id,"anchor_message_id":anchor_message_id,"expected_source_version":expected_source_version,"start_char":start_char,"max_chars":2400,"before":1,"after":1}))?.to_string())
}
