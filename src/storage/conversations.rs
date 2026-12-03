//! 会话与消息存取（从 `Store` 抽出）。
//!
//! conversations（含主对话流/wiki 页对话/归档）+ messages（父子链、token_usage）。
//! 会话标题缺省时由首条用户消息派生（derive_conversation_title）。

use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use super::{ConversationSummary, DailyTokenUsage, MessageSummary, RecentUserMessage, Store};

impl Store {
    pub fn recent_user_messages(
        &self,
        limit: usize,
        max_chars: usize,
    ) -> Result<Vec<RecentUserMessage>> {
        self.recent_user_messages_for_context(limit, max_chars, None)
    }

    /// With a current conversation, recall only other ordinary conversations.
    /// The single main UI already shows current messages and excludes wiki chats.
    pub fn recent_user_messages_for_context(
        &self,
        limit: usize,
        max_chars: usize,
        current_conversation: Option<&str>,
    ) -> Result<Vec<RecentUserMessage>> {
        let mut statement = self.connection.prepare(
            "SELECT m.conversation_id, substr(m.content, 1, ?2) FROM messages m
         JOIN conversations c ON c.id = m.conversation_id
         WHERE m.role = 'user'
           AND (?3 IS NULL OR (m.conversation_id != ?3
                AND c.wiki_page_slug IS NULL AND c.assistant_mode != 'knowledge_mentor'))
         ORDER BY m.created_at DESC, m.rowid DESC
         LIMIT ?1",
        )?;
        let rows = statement.query_map(
            params![limit as i64, max_chars as i64, current_conversation],
            |row| {
                Ok(RecentUserMessage {
                    conversation_id: row.get(0)?,
                    content: row.get(1)?,
                })
            },
        )?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }

    // Conversation management

    pub fn create_conversation(&self, title: Option<&str>, tag: Option<&str>) -> Result<String> {
        let id = Uuid::new_v4().to_string();
        let now = chrono::Utc::now().to_rfc3339();
        let transaction = self.begin_write_transaction()?;
        self.connection.execute(
        "INSERT INTO conversations (id, title, tag, assistant_mode, created_at, updated_at) VALUES (?1, ?2, ?3, 'personal_secretary', ?4, ?4)",
        params![id, title, tag, now],
    )?;
        self.sync_record_conversation(&id, false)?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(id)
    }

    /// 查询某个知识页是否已有处理会话（页内 AI 聊天），返回会话 id
    pub fn find_wiki_chat_conversation(&self, wiki_page_slug: &str) -> Result<Option<String>> {
        let mut statement = self.connection.prepare(
            "SELECT id FROM conversations
         WHERE wiki_page_slug = ?1 AND archived = 0
         ORDER BY updated_at DESC LIMIT 1",
        )?;
        let id = statement
            .query_row(params![wiki_page_slug], |row| row.get::<_, String>(0))
            .optional()?;
        Ok(id)
    }

    /// 为知识页创建处理会话（带 wiki_page_slug 关联）
    pub fn create_wiki_chat_conversation(
        &self,
        wiki_page_slug: &str,
        title: &str,
    ) -> Result<String> {
        let id = Uuid::new_v4().to_string();
        let now = chrono::Utc::now().to_rfc3339();
        let tx = self.begin_write_transaction()?;
        self.connection.execute(
        "INSERT INTO conversations (id, title, tag, wiki_page_slug, assistant_mode, created_at, updated_at)
         VALUES (?1, ?2, 'idea', ?3, 'knowledge_mentor', ?4, ?4)",
        params![id, title, wiki_page_slug, now],
    )?;
        self.sync_record_conversation(&id, false)?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(id)
    }

    /// 查询某个目标是否已有专属讨论会话，返回会话 id
    pub fn find_goal_chat_conversation(&self, goal_id: &str) -> Result<Option<String>> {
        let mut statement = self.connection.prepare(
            "SELECT id FROM conversations
         WHERE goal_id = ?1 AND archived = 0
         ORDER BY updated_at DESC LIMIT 1",
        )?;
        let id = statement
            .query_row(params![goal_id], |row| row.get::<_, String>(0))
            .optional()?;
        Ok(id)
    }

    /// 为目标创建专属讨论会话（带 goal_id 关联，goal_mentor 角色）
    pub fn create_goal_chat_conversation(&self, goal_id: &str, title: &str) -> Result<String> {
        let id = Uuid::new_v4().to_string();
        let now = chrono::Utc::now().to_rfc3339();
        let tx = self.begin_write_transaction()?;
        self.connection.execute(
        "INSERT INTO conversations (id, title, tag, goal_id, assistant_mode, created_at, updated_at)
         VALUES (?1, ?2, 'idea', ?3, 'goal_mentor', ?4, ?4)",
        params![id, title, goal_id, now],
    )?;
        self.sync_record_conversation(&id, false)?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(id)
    }

    /// 把一个 goal_mentor 会话认领为某目标的专属讨论会话（出生即带身份）。
    ///
    /// 工作室里 create_plan / create_goal 提议确认落库后调用：把当前会话的
    /// `goal_id` 绑定为第一步 goal，此后 `find_goal_chat_conversation` 直接
    /// 命中本会话，立项历史无缝延续，不需要搬移消息。调用方保证 goal
    /// 刚在本事务创建；绑定与目标创建同事务提交，同步随
    /// ConversationChanged 捕获。
    pub fn bind_goal_chat_conversation(&self, conversation_id: &str, goal_id: &str) -> Result<()> {
        let tx = self.begin_write_transaction()?;
        let now = chrono::Utc::now().to_rfc3339();
        let changed = self.connection.execute(
            "UPDATE conversations SET goal_id = ?2, updated_at = ?3
             WHERE id = ?1 AND assistant_mode = 'goal_mentor'
               AND (goal_id IS NULL OR NOT EXISTS(
                   SELECT 1 FROM goals g WHERE g.id = conversations.goal_id))",
            params![conversation_id, goal_id, now],
        )?;
        anyhow::ensure!(changed == 1, "会话不存在或已绑定其他目标");
        self.sync_record_conversation(conversation_id, false)?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(())
    }

    /// 获取（不存在则创建）目标工作室会话：AI 立项/拆解专用，保留 id。
    ///
    /// 不绑定 goal_id（意图尚未成为目标），提示词由 system_context 的
    /// 「目标工作室」分支注入；不进普通对话清单（见 `list_conversations`）。
    /// 保留 id 让多端收敛到同一行，不会出现多个工作室。
    ///
    /// 复用语义（出生即带身份）：工作室 = 「goal_mentor 且目标尚不存在」
    /// 的空闲会话。计划确认落库后由 `bind_goal_chat_conversation` 认领，
    /// 之后同会话自动变为目标专属讨论——立项历史无缝延续。这里按同样
    /// 条件找最近的空闲会话（含保留 id `goal-studio`）；没有才新建。
    pub fn ensure_goal_studio_conversation(&self) -> Result<String> {
        let id = super::GOAL_STUDIO_CONVERSATION_ID;
        // 空闲会话：goal_mentor 且 goal_id 为空或指向已不存在的目标，
        // 未归档；保留 id 优先，其次最近更新的。
        let idle: Option<String> = self
            .connection
            .query_row(
                "SELECT c.id FROM conversations c
             WHERE c.assistant_mode = 'goal_mentor' AND c.archived = 0
               AND c.wiki_page_slug IS NULL
               AND (c.goal_id IS NULL OR NOT EXISTS(
                   SELECT 1 FROM goals g WHERE g.id = c.goal_id))
             ORDER BY (c.id = ?1) DESC, c.updated_at DESC LIMIT 1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(idle_id) = idle {
            if idle_id != id {
                return Ok(idle_id);
            }
            // 命中保留 id：仅处理归档兑底，直接返回。
            return Ok(id.to_string());
        }
        let archived: Option<bool> = self
            .connection
            .query_row(
                "SELECT archived FROM conversations WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(archived) = archived {
            if archived {
                // 兜底：工作室是目标页固定入口，被归档过就静默取回。
                // 归档兑底后重新走空闲判定（可能已绑定目标，不再复用）。
                let now = chrono::Utc::now().to_rfc3339();
                let tx = self.begin_write_transaction()?;
                self.connection.execute(
                    "UPDATE conversations SET archived = 0, updated_at = ?2 WHERE id = ?1",
                    params![id, now],
                )?;
                self.sync_record_conversation(id, false)?;
                if let Some(tx) = tx {
                    tx.commit()?;
                }
                return self.ensure_goal_studio_conversation();
            }
            // 未归档但被认领（goal_id 指向存活的 goal）：不再当工作室，
            // 新建一个空闲会话。
            let now = chrono::Utc::now().to_rfc3339();
            let fresh = Uuid::new_v4().to_string();
            let tx = self.begin_write_transaction()?;
            self.connection.execute(
                "INSERT INTO conversations (id, title, tag, goal_id, assistant_mode, created_at, updated_at)
                 VALUES (?1, '目标工作室', 'idea', NULL, 'goal_mentor', ?2, ?2)",
                params![fresh, now],
            )?;
            self.sync_record_conversation(&fresh, false)?;
            if let Some(tx) = tx {
                tx.commit()?;
            }
            return Ok(fresh);
        }
        let now = chrono::Utc::now().to_rfc3339();
        let tx = self.begin_write_transaction()?;
        self.connection.execute(
            "INSERT OR IGNORE INTO conversations (id, title, tag, goal_id, assistant_mode, created_at, updated_at)
             VALUES (?1, '目标工作室', 'idea', NULL, 'goal_mentor', ?2, ?2)",
            params![id, now],
        )?;
        self.sync_record_conversation(id, false)?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(id.to_string())
    }

    pub fn list_conversations(&self) -> Result<Vec<ConversationSummary>> {
        let mut statement = self.connection.prepare(
            "SELECT c.id, c.title, c.tag, c.created_at, c.updated_at, c.archived,
                c.wiki_page_slug, c.assistant_mode, c.goal_id,
                COUNT(m.id) as message_count,
                (SELECT m2.content FROM messages m2
                 WHERE m2.conversation_id = c.id
                 ORDER BY COALESCE((SELECT logical_clock FROM sync_message_order WHERE message_id=m2.id),0) DESC, m2.created_at DESC, m2.id DESC LIMIT 1) as last_message
         FROM conversations c
         LEFT JOIN messages m ON m.conversation_id = c.id
         WHERE c.archived = 0 AND c.wiki_page_slug IS NULL AND c.goal_id IS NULL
           AND c.id <> 'goal-studio'
         GROUP BY c.id
         ORDER BY c.updated_at DESC, c.id DESC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(ConversationSummary {
                id: row.get(0)?,
                title: row.get(1)?,
                tag: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
                message_count: row.get(9)?,
                last_message_preview: row.get(10)?,
                archived: row.get(5)?,
                wiki_page_slug: row.get(6)?,
                assistant_mode: row.get(7)?,
                goal_id: row.get(8)?,
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }

    /// Archived conversations, newest first.
    pub fn list_archived_conversations(&self) -> Result<Vec<ConversationSummary>> {
        let mut statement = self.connection.prepare(
            "SELECT c.id, c.title, c.tag, c.created_at, c.updated_at, c.archived,
                c.wiki_page_slug, c.assistant_mode, c.goal_id,
                COUNT(m.id) as message_count,
                (SELECT m2.content FROM messages m2
                 WHERE m2.conversation_id = c.id
                 ORDER BY COALESCE((SELECT logical_clock FROM sync_message_order WHERE message_id=m2.id),0) DESC, m2.created_at DESC, m2.id DESC LIMIT 1) as last_message
         FROM conversations c
         LEFT JOIN messages m ON m.conversation_id = c.id
         WHERE c.archived = 1 AND c.wiki_page_slug IS NULL AND c.goal_id IS NULL
         GROUP BY c.id
         ORDER BY c.updated_at DESC, c.id DESC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(ConversationSummary {
                id: row.get(0)?,
                title: row.get(1)?,
                tag: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
                message_count: row.get(9)?,
                last_message_preview: row.get(10)?,
                archived: row.get(5)?,
                wiki_page_slug: row.get(6)?,
                assistant_mode: row.get(7)?,
                goal_id: row.get(8)?,
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }

    pub fn rename_conversation(&self, conversation_id: &str, title: &str) -> Result<()> {
        let transaction = self.begin_write_transaction()?;
        let now = chrono::Utc::now().to_rfc3339();
        self.connection.execute(
            "UPDATE conversations SET title = ?1, updated_at = ?2 WHERE id = ?3",
            params![title, now, conversation_id],
        )?;
        self.sync_record_conversation(conversation_id, false)?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(())
    }

    pub fn set_conversation_archived(&self, conversation_id: &str, archived: bool) -> Result<()> {
        let transaction = self.begin_write_transaction()?;
        let now = chrono::Utc::now().to_rfc3339();
        self.connection.execute(
            "UPDATE conversations SET archived = ?1, updated_at = ?2 WHERE id = ?3",
            params![archived as i64, now, conversation_id],
        )?;
        self.sync_record_conversation(conversation_id, false)?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(())
    }

    /// 删除已归档的普通对话；知识页专用会话和未归档对话均拒绝删除。
    pub fn delete_archived_conversation(&self, conversation_id: &str) -> Result<bool> {
        let transaction = self.begin_write_transaction()?;
        let eligible: bool = self.connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM conversations WHERE id=?1 AND archived=1 AND wiki_page_slug IS NULL)",
        [conversation_id], |row| row.get(0))?;
        if !eligible {
            return Ok(false);
        }
        self.sync_record_conversation(conversation_id, true)?;
        self.connection.execute(
            "UPDATE input_records SET message_id=NULL WHERE message_id IN (SELECT id FROM messages WHERE conversation_id=?1)",
            [conversation_id],
        )?;
        let deleted = self
            .connection
            .execute("DELETE FROM conversations WHERE id=?1", [conversation_id])?
            > 0;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(deleted)
    }

    pub fn get_conversation(&self, conversation_id: &str) -> Result<Option<ConversationSummary>> {
        self.connection
            .query_row(
                "SELECT c.id, c.title, c.tag, c.created_at, c.updated_at, c.archived,
                    c.wiki_page_slug, c.assistant_mode, c.goal_id,
                    COUNT(m.id) as message_count,
                    (SELECT m2.content FROM messages m2
                     WHERE m2.conversation_id = c.id
                     ORDER BY COALESCE((SELECT logical_clock FROM sync_message_order WHERE message_id=m2.id),0) DESC, m2.created_at DESC, m2.id DESC LIMIT 1) as last_message
             FROM conversations c
             LEFT JOIN messages m ON m.conversation_id = c.id
             WHERE c.id = ?1
             GROUP BY c.id",
                [conversation_id],
                |row| {
                    Ok(ConversationSummary {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        tag: row.get(2)?,
                        created_at: row.get(3)?,
                        updated_at: row.get(4)?,
                        message_count: row.get(9)?,
                        last_message_preview: row.get(10)?,
                        archived: row.get(5)?,
                        wiki_page_slug: row.get(6)?,
                        assistant_mode: row.get(7)?,
                        goal_id: row.get(8)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    // Message management
    pub fn send_message(
        &self,
        conversation_id: &str,
        role: &str,
        content: &str,
        parent_message_id: Option<&str>,
    ) -> Result<String> {
        self.send_message_with_input(conversation_id, role, content, parent_message_id, None)
    }

    pub(crate) fn send_message_with_input(
        &self,
        conversation_id: &str,
        role: &str,
        content: &str,
        parent_message_id: Option<&str>,
        input_message_id: Option<&str>,
    ) -> Result<String> {
        let transaction = self.begin_write_transaction()?;
        let id = self.insert_message_with_kind(
            conversation_id,
            role,
            content,
            parent_message_id,
            input_message_id,
            "chat",
            None,
        )?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(id)
    }

    /// 插入一条消息。调用方若需要把消息与业务写入放在同一事务里，必须先
    /// `begin_write_transaction`；本方法只借用当前连接，不自行提交。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn insert_message_with_kind(
        &self,
        conversation_id: &str,
        role: &str,
        content: &str,
        parent_message_id: Option<&str>,
        input_message_id: Option<&str>,
        kind: &str,
        message_ref: Option<&str>,
    ) -> Result<String> {
        let id = Uuid::new_v4().to_string();
        let now = chrono::Utc::now().to_rfc3339();

        self.connection.execute(
            "INSERT INTO messages (id, conversation_id, parent_message_id, role, content, created_at, kind, ref)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                conversation_id,
                parent_message_id,
                role,
                content,
                now,
                kind,
                message_ref
            ],
        )?;

        // Update conversation timestamp
        self.connection.execute(
            "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
            params![now, conversation_id],
        )?;

        if let Some(input) = input_message_id {
            self.connection.execute(
                "INSERT INTO message_response_links(message_id,input_message_id) VALUES(?1,?2)",
                params![id, input],
            )?;
        }
        self.sync_record_message(&id)?;
        Ok(id)
    }

    // Token usage tracking
    /// 记录一次 AI 调用的 token 用量（provider 返回的 usage；缺失时由调用方本地估算兜底）
    pub fn record_token_usage(
        &self,
        conversation_id: Option<&str>,
        prompt_tokens: i64,
        completion_tokens: i64,
        total_tokens: i64,
        model: Option<&str>,
    ) -> Result<()> {
        self.connection.execute(
        "INSERT INTO token_usage (id, conversation_id, prompt_tokens, completion_tokens, total_tokens, model, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            Uuid::new_v4().to_string(),
            conversation_id,
            prompt_tokens,
            completion_tokens,
            total_tokens,
            model,
            chrono::Utc::now().to_rfc3339(),
        ],
    )?;
        Ok(())
    }

    /// 按天聚合最近 N 天的 token 用量（含当天），按日期倒序
    pub fn daily_token_usage(&self, days: u32) -> Result<Vec<DailyTokenUsage>> {
        let offset = format!("-{} days", days);
        let mut statement = self.connection.prepare(
            "SELECT substr(created_at, 1, 10) AS day,
                SUM(prompt_tokens), SUM(completion_tokens), SUM(total_tokens), COUNT(*)
         FROM token_usage
         WHERE created_at >= datetime('now', ?1)
         GROUP BY day
         ORDER BY day DESC",
        )?;
        let rows = statement.query_map(params![offset], |row| {
            Ok(DailyTokenUsage {
                date: row.get(0)?,
                prompt_tokens: row.get(1)?,
                completion_tokens: row.get(2)?,
                total_tokens: row.get(3)?,
                call_count: row.get(4)?,
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }

    pub(crate) fn context_for_input(
        &self,
        conversation_id: &str,
        input_message_id: &str,
    ) -> Result<Vec<MessageSummary>> {
        let messages = self.list_messages(conversation_id)?;
        let index = messages
            .iter()
            .position(|m| m.id == input_message_id && m.role == "user")
            .ok_or_else(|| anyhow::anyhow!("生成输入不存在、不是用户消息或不属于此会话"))?;
        let earlier: std::collections::HashMap<_, _> = messages[..index]
            .iter()
            .enumerate()
            .filter(|(_, m)| m.role == "user")
            .map(|(i, m)| (m.id.clone(), i))
            .collect();
        let replies: std::collections::HashMap<String, String> = self.connection.prepare(
            "SELECT l.message_id,l.input_message_id FROM message_response_links l JOIN messages m ON m.id=l.message_id WHERE m.conversation_id=?1
             UNION ALL SELECT r.final_message_id,r.input_message_id FROM chat_runs r WHERE r.conversation_id=?1 AND r.status='completed' AND r.final_message_id IS NOT NULL
               AND NOT EXISTS(SELECT 1 FROM message_response_links l WHERE l.message_id=r.final_message_id)",
        )?.query_map([conversation_id], |r| Ok((r.get(0)?,r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        // Saved queue inputs can precede their answers in wall-clock order. Put
        // each completed answer back into its owning turn before selecting or
        // summarizing history; never rewrite the original messages/timestamps.
        // Unassociated legacy messages keep their order within their old turn.
        let mut turns = std::collections::BTreeMap::<Option<usize>, Vec<MessageSummary>>::new();
        let mut current_turn = None;
        // 习惯问候是独立的一轮：它没有 response link，不能沿用「未关联的
        // assistant 归入当前 user turn」旧规则；回答消息按 parent 归到同一轮。
        let mut nudge_turns = std::collections::HashMap::<String, usize>::new();
        for (position, message) in messages.into_iter().enumerate() {
            let answer_turn = (message.role == "assistant" && message.kind != "background_result")
                .then(|| {
                    replies
                        .get(&message.id)
                        .and_then(|input| earlier.get(input))
                        .copied()
                })
                .flatten();
            if let Some(owner) = answer_turn {
                turns.entry(Some(owner)).or_default().push(message);
            } else if position <= index {
                if message.kind == "habit_nudge" {
                    nudge_turns.insert(message.id.clone(), position);
                    current_turn = Some(position);
                    turns.entry(current_turn).or_default().push(message);
                    continue;
                }
                if message.kind == "habit_checkin"
                    && let Some(owner) = message
                        .parent_message_id
                        .as_ref()
                        .and_then(|id| nudge_turns.get(id))
                        .copied()
                {
                    turns.entry(Some(owner)).or_default().push(message);
                    current_turn = Some(owner);
                    continue;
                }
                if message.role == "user" {
                    current_turn = Some(position);
                }
                turns.entry(current_turn).or_default().push(message);
            }
        }
        Ok(turns.into_values().flatten().collect())
    }

    pub(crate) fn snapshot_for_input(
        &self,
        conversation_id: &str,
        input_message_id: &str,
    ) -> Result<Store> {
        let mut store = Store::open(&self.path)?;
        store.provider_master = self.provider_master;
        let mut messages = store.context_for_input(conversation_id, input_message_id)?;
        let context_basis_hash = super::chat_runs::context_basis_hash(&messages)?;
        // A failed/cancelled run is disposable provider context. Remove only
        // that turn; earlier durable history remains available to normal
        // budget fitting, which can prune it if needed.
        if let Some(snapshot) = store.context_snapshot(conversation_id)? {
            let failed = serde_json::from_str::<serde_json::Value>(&snapshot.state_json)
                .ok()
                .and_then(|state| {
                    state["last_status"]
                        .as_str()
                        .map(|s| matches!(s, "failed" | "cancelled"))
                })
                .unwrap_or(false);
            if failed {
                if let Some(boundary) = snapshot.boundary_message_id.as_deref()
                    && boundary != input_message_id
                    && let Some(start) = messages.iter().position(|message| message.id == boundary)
                {
                    let end = messages[start + 1..]
                        .iter()
                        .position(|message| message.role == "user")
                        .map(|offset| start + 1 + offset)
                        .unwrap_or(messages.len());
                    messages.drain(start..end);
                }
            }
        }
        store.conversation_snapshot = Some(super::ConversationSnapshot {
            conversation_id: conversation_id.to_owned(),
            input_message_id: input_message_id.to_owned(),
            context_basis_hash: Some(context_basis_hash),
            messages: messages.into(),
        });
        Ok(store)
    }

    pub fn list_messages(&self, conversation_id: &str) -> Result<Vec<MessageSummary>> {
        if let Some(snapshot) = &self.conversation_snapshot {
            if snapshot.conversation_id == conversation_id {
                return Ok(snapshot.messages.to_vec());
            }
        }
        let mut statement = self.connection.prepare(
            "SELECT m.id, m.conversation_id, m.parent_message_id, m.role, m.content, m.created_at, l.input_message_id, m.kind, m.ref
         FROM messages m
             LEFT JOIN sync_message_order s ON s.message_id=m.id
             LEFT JOIN message_response_links l ON l.message_id=m.id
         WHERE m.conversation_id = ?1
         ORDER BY COALESCE(s.logical_clock,0), COALESCE(s.origin_stream_id,''),
             COALESCE(s.origin_sequence,0), m.created_at, m.id",
        )?;
        let rows = statement.query_map([conversation_id], |row| {
            Ok(MessageSummary {
                id: row.get(0)?,
                conversation_id: row.get(1)?,
                parent_message_id: row.get(2)?,
                role: row.get(3)?,
                content: row.get(4)?,
                created_at: row.get(5)?,
                input_message_id: row.get(6)?,
                kind: row.get(7)?,
                message_ref: row.get(8)?,
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }

    /// 展示序：assistant 回复锚定到其输入消息（message_response_links），
    /// 保证队列场景下发两条消息显示为一问一答交错，而不是两个回合的
    /// 时间线连排（回复提交时刻晚于第二条输入的提交时刻）。AI 因果序仍走
    /// [`Self::list_messages`]（同步时钟序），本函数只服务 UI。
    pub fn list_messages_for_display(&self, conversation_id: &str) -> Result<Vec<MessageSummary>> {
        let mut statement = self.connection.prepare(
            "SELECT m.id, m.conversation_id, m.parent_message_id, m.role, m.content, m.created_at, l.input_message_id, m.kind, m.ref
         FROM messages m
             LEFT JOIN sync_message_order s ON s.message_id=m.id
             LEFT JOIN message_response_links l ON l.message_id=m.id
             LEFT JOIN sync_message_order si ON si.message_id=l.input_message_id AND m.kind<>'background_result'
         WHERE m.conversation_id = ?1
         ORDER BY COALESCE(si.logical_clock, s.logical_clock, 0),
             CASE WHEN m.role = 'assistant' THEN 1 ELSE 0 END,
             COALESCE(s.logical_clock,0), COALESCE(s.origin_stream_id,''),
             COALESCE(s.origin_sequence,0), m.created_at, m.id",
        )?;
        let rows = statement.query_map([conversation_id], |row| {
            Ok(MessageSummary {
                id: row.get(0)?,
                conversation_id: row.get(1)?,
                parent_message_id: row.get(2)?,
                role: row.get(3)?,
                content: row.get(4)?,
                created_at: row.get(5)?,
                input_message_id: row.get(6)?,
                kind: row.get(7)?,
                message_ref: row.get(8)?,
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }

    /// 某会话最后 N 条 chat 轮次（kind='chat'、role ∈ user/assistant），
    /// 时间正序、内容不截断。用于目标讨论的承接展示：只要尾部几条完整
    /// 原文，不把整个会话拉到 UI。非 chat 消息（nudge/insight/brief）
    /// 不算入条数，也不返回。
    pub fn list_recent_chat_messages(
        &self,
        conversation_id: &str,
        limit: usize,
    ) -> Result<Vec<MessageSummary>> {
        if let Some(snapshot) = &self.conversation_snapshot {
            if snapshot.conversation_id == conversation_id {
                let filtered: Vec<MessageSummary> = snapshot
                    .messages
                    .iter()
                    .filter(|m| m.kind == "chat" && (m.role == "user" || m.role == "assistant"))
                    .cloned()
                    .collect();
                let start = filtered.len().saturating_sub(limit);
                return Ok(filtered[start..].to_vec());
            }
        }
        // 按展示排序倒序取尾部 N 条，翻回时间正序在 Rust 里做（reverse）。
        // 不写成「子查询 + 外层重排」：展示排序键用的是 join 别名
        // （s / si），子查询外层看不到它们，写出来只会报 no such column。
        let mut statement = self.connection.prepare(
            "SELECT m.id, m.conversation_id, m.parent_message_id, m.role, m.content, m.created_at, l.input_message_id, m.kind, m.ref
             FROM messages m
                 LEFT JOIN sync_message_order s ON s.message_id=m.id
                 LEFT JOIN message_response_links l ON l.message_id=m.id
                 LEFT JOIN sync_message_order si ON si.message_id=l.input_message_id
             WHERE m.conversation_id = ?1 AND m.kind = 'chat'
               AND m.role IN ('user','assistant')
             ORDER BY COALESCE(si.logical_clock, s.logical_clock, 0) DESC,
                 COALESCE(s.logical_clock,0) DESC, COALESCE(s.origin_stream_id,'') DESC,
                 COALESCE(s.origin_sequence,0) DESC, m.created_at DESC, m.id DESC
             LIMIT ?2",
        )?;
        let rows = statement.query_map(params![conversation_id, limit as i64], |row| {
            Ok(MessageSummary {
                id: row.get(0)?,
                conversation_id: row.get(1)?,
                parent_message_id: row.get(2)?,
                role: row.get(3)?,
                content: row.get(4)?,
                created_at: row.get(5)?,
                input_message_id: row.get(6)?,
                kind: row.get(7)?,
                message_ref: row.get(8)?,
            })
        })?;
        let mut messages = rows
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(anyhow::Error::from)?;
        messages.reverse(); // 倒序取的尾部，翻回时间正序供阅读
        Ok(messages)
    }

    // Get child messages of a specific message (for branching conversations)
    pub fn get_child_messages(&self, parent_id: &str) -> Result<Vec<MessageSummary>> {
        let mut statement = self.connection.prepare(
            "SELECT id, conversation_id, parent_message_id, role, content, created_at, NULL, kind, ref
         FROM messages
         WHERE parent_message_id = ?1
         ORDER BY created_at ASC, id ASC",
        )?;
        let rows = statement.query_map([parent_id], |row| {
            Ok(MessageSummary {
                id: row.get(0)?,
                conversation_id: row.get(1)?,
                parent_message_id: row.get(2)?,
                role: row.get(3)?,
                content: row.get(4)?,
                created_at: row.get(5)?,
                input_message_id: row.get(6)?,
                kind: row.get(7)?,
                message_ref: row.get(8)?,
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }

    /// 单条消息文本（对话影子校验预筛用；消息不存在返回 None）。
    pub fn message_content(&self, message_id: &str) -> Result<Option<String>> {
        self.connection
            .query_row(
                "SELECT content FROM messages WHERE id = ?1",
                [message_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    // Get the message chain from root to a specific message
    pub fn get_message_chain(&self, message_id: &str) -> Result<Vec<MessageSummary>> {
        let mut chain = Vec::new();
        let mut current_id = Some(message_id.to_string());

        while let Some(id) = current_id {
            let message: MessageSummary = self.connection.query_row(
                "SELECT id, conversation_id, parent_message_id, role, content, created_at, NULL, kind, ref
             FROM messages WHERE id = ?1",
                [&id],
                |row| {
                    Ok(MessageSummary {
                        id: row.get(0)?,
                        conversation_id: row.get(1)?,
                        parent_message_id: row.get(2)?,
                        role: row.get(3)?,
                        content: row.get(4)?,
                        created_at: row.get(5)?,
                        input_message_id: row.get(6)?,
                        kind: row.get(7)?,
                        message_ref: row.get(8)?,
                    })
                },
            )?;

            current_id = message.parent_message_id.clone();
            chain.push(message);
        }

        chain.reverse(); // Root to leaf order
        Ok(chain)
    }
}

#[cfg(test)]
#[path = "conversations_display_tests.rs"]
mod display_order_tests;
