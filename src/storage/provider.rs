//! AI provider 配置存取（从 `Store` 抽出，同 crate `impl Store` 块）。
//!
//! 多配置 + 单激活语义：`is_active` 由 partial unique index 强制最多一条 = 1；
//! `set_active`/`save` 用 IMMEDIATE 事务避免并发下的激活竞态（见 deep review B1）。

use anyhow::Result;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use uuid::Uuid;

use super::Store;
use super::adapter::{AiProviderConfig, AiProviderConfigRow};

impl Store {
    pub(crate) fn save_provider_capacity(
        &self,
        id: &str,
        window: Option<i64>,
        output: Option<i64>,
    ) -> Result<()> {
        let transaction = self.begin_write_transaction()?;
        let model: String = self
            .connection
            .query_row(
                "SELECT model FROM ai_provider_configs WHERE id=?1",
                [id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| anyhow::anyhow!("渠道配置不存在"))?;
        crate::ai::capacity::RequestCapacity::resolve(&model, window, output)?;
        let changed = self.connection.execute(
            "UPDATE ai_provider_configs SET context_window=?2,max_tokens=?3,updated_at=?4 WHERE id=?1",
            params![id, window, output, chrono::Utc::now().to_rfc3339()],
        )?;
        anyhow::ensure!(changed == 1, "渠道配置不存在");
        self.sync_mark_provider_dirty()?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(())
    }

    pub(crate) fn provider_edit_token(&self, id: &str) -> Result<String> {
        Ok(self.connection.query_row(
            "SELECT token FROM provider_edit_tokens WHERE config_id=?1",
            [id],
            |r| r.get(0),
        )?)
    }

    pub(crate) fn validate_provider_edit_token(&self, id: &str, token: Option<&str>) -> Result<()> {
        anyhow::ensure!(
            !self.connection.is_autocommit(),
            "provider_edit_requires_transaction"
        );
        if self.sync_identity()?.is_some() || token.is_some() {
            let current = self.provider_edit_token(id)?;
            anyhow::ensure!(
                token == Some(current.as_str()),
                "provider_edit_basis_changed（配置已变化，请重新打开编辑器）"
            );
        }
        Ok(())
    }

    pub fn upsert_ai_provider_config(
        &self,
        base_url: &str,
        model: &str,
        api_key: &str,
    ) -> Result<()> {
        // 兼容旧接口：以固定名 'default' 保存（若库中无激活配置则该条会自动激活）
        self.save_ai_provider_config(
            None,
            "default",
            "openai-compatible",
            base_url,
            model,
            api_key,
            0.7,
            None,
        )?;
        Ok(())
    }

    /// 列出全部 AI provider 配置（支持多配置，仅一个 is_active=1）
    pub fn list_ai_provider_configs(&self) -> Result<Vec<AiProviderConfigRow>> {
        let mut statement = self.connection.prepare(
        "SELECT id,name,provider_type,base_url,model,api_key_source,is_active,temperature,max_tokens,context_window
         FROM ai_provider_configs ORDER BY created_at ASC, id ASC",
    )?;
        let rows = statement
            .query_map([], |row| {
                Ok(AiProviderConfigRow {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    provider_type: row.get(2)?,
                    base_url: row.get(3)?,
                    model: row.get(4)?,
                    api_key_source: row.get(5)?,
                    has_api_key: false,
                    is_active: row.get::<_, i64>(6)? != 0,
                    temperature: row.get(7)?,
                    max_tokens: row.get(8)?,
                    context_window: row.get(9)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut rows_out = Vec::with_capacity(rows.len());
        // has_api_key 要看密封表（明文列在开启密封时恒空），逐行判：
        // read_provider_key 解密封存需要 master，但「是否配置」只需存在性，
        // 所以这里只查表不解密 —— 锁定态下也能正确标警告。
        for mut row in rows {
            let id = row.id.clone();
            let plaintext: Option<String> = self.connection.query_row(
                "SELECT api_key FROM ai_provider_configs WHERE id=?1",
                [&id],
                |r| r.get(0),
            )?;
            let sealed: bool = self.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM provider_key_secrets WHERE config_id=?1)",
                [&id],
                |r| r.get(0),
            )?;
            row.has_api_key = sealed || plaintext.map(|k| !k.trim().is_empty()).unwrap_or(false);
            rows_out.push(row);
        }
        Ok(rows_out)
    }

    /// Full provider configurations for runtime failover, including secrets.
    /// Disabled profiles are excluded; the active provider is returned first,
    /// followed by creation order.
    pub fn list_ai_provider_configs_for_runtime(&self) -> Result<Vec<AiProviderConfig>> {
        let tx = if self.connection.is_autocommit() {
            Some(self.connection.unchecked_transaction()?)
        } else {
            None
        };
        let mut statement = self.connection.prepare(
            "SELECT id,name,provider_type,base_url,model,api_key_source,
                COALESCE(api_key,''),is_active,temperature,max_tokens,context_window
         FROM ai_provider_configs
         WHERE enabled=1
         ORDER BY (id = COALESCE((SELECT config_id FROM ai_provider_runtime_active WHERE singleton=1), '')) DESC,
             is_active DESC,
             COALESCE((SELECT position FROM ai_provider_sync_order WHERE config_id=ai_provider_configs.id), 9223372036854775807),
             created_at ASC, id ASC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(AiProviderConfig {
                id: row.get(0)?,
                name: row.get(1)?,
                provider_type: row.get(2)?,
                base_url: row.get(3)?,
                model: row.get(4)?,
                api_key_source: row.get(5)?,
                api_key: row.get(6)?,
                is_active: row.get::<_, i64>(7)? != 0,
                temperature: row.get(8)?,
                max_tokens: row.get(9)?,
                context_window: row.get(10)?,
            })
        })?;
        let mut configs = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        for config in &mut configs {
            config.api_key = self.resolve_secret_placeholders(
                &self.read_provider_key(&config.id)?.unwrap_or_default(),
            )?;
        }
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(configs)
    }

    /// 新增 / 编辑 AI provider 配置。id 为空则新建；
    /// 新建且当前无激活配置时自动激活。api_key 传空串表示保留已有 key 不变。
    pub fn save_ai_provider_config(
        &self,
        id: Option<&str>,
        name: &str,
        provider_type: &str,
        base_url: &str,
        model: &str,
        api_key: &str,
        temperature: f64,
        max_tokens: Option<i64>,
    ) -> Result<String> {
        let sync_transaction = self.begin_write_transaction()?;
        let now = chrono::Utc::now().to_rfc3339();
        if let Some(pid) = id {
            if !pid.is_empty() {
                let exists: bool = self.connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM ai_provider_configs WHERE id=?1)",
                    [pid],
                    |r| r.get(0),
                )?;
                if !exists {
                    anyhow::bail!("未找到要更新的配置（id={pid}）");
                }
                let next_key = if api_key.is_empty() {
                    self.read_provider_key(pid)?
                } else {
                    Some(api_key.to_owned())
                };
                let changed = self.connection.execute(
                    "UPDATE ai_provider_configs SET
                   name=?1, provider_type=?2, base_url=?3, model=?4,
                   api_key_source='database',
                   api_key=NULL,
                   temperature=?5, max_tokens=?6, updated_at=?7
                 WHERE id=?8",
                    params![
                        name,
                        provider_type,
                        base_url,
                        model,
                        temperature,
                        max_tokens,
                        now,
                        pid
                    ],
                )?;
                if changed == 0 {
                    anyhow::bail!("未找到要更新的配置（id={pid}）");
                }
                self.write_provider_key_on(pid, next_key.as_deref())?;
                self.sync_mark_provider_dirty()?;
                if let Some(transaction) = sync_transaction {
                    transaction.commit()?;
                }
                return Ok(pid.to_string());
            }
        }
        // 新建：若库中尚无激活配置，则自动激活（保证始终存在激活项）。
        // count 与 insert 必须同属一个写事务：两个并发「首次新建」若各自
        // 先查后写，会同时算出 has_active=0 并双双写入 is_active=1（P2-2）。
        let transaction = if self.connection.is_autocommit() {
            Some(Transaction::new_unchecked(
                &self.connection,
                TransactionBehavior::Immediate,
            )?)
        } else {
            None
        };
        let has_active: i64 = self.connection.query_row(
            "SELECT COUNT(*) FROM ai_provider_configs WHERE is_active=1",
            [],
            |r| r.get(0),
        )?;
        let new_id = Uuid::new_v4().to_string();
        let new_active = if has_active == 0 { 1 } else { 0 };
        self.connection
        .execute(
            "INSERT INTO ai_provider_configs
             (id,name,provider_type,base_url,model,api_key_source,api_key,is_active,temperature,max_tokens,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,'database',NULL,?6,?7,?8,?9,?9)",
            params![new_id, name, provider_type, base_url, model, new_active, temperature, max_tokens, now],
        )
        .map_err(|e| {
            let msg = e.to_string();
            if msg.contains("UNIQUE constraint failed: ai_provider_configs.name") {
                anyhow::anyhow!("配置名「{name}」已存在，请换一个名称")
            } else if msg.contains("UNIQUE constraint failed: ai_provider_configs.is_active") {
                // IMMEDIATE 串行化后正常极难触发，保留友好映射兜底
                anyhow::anyhow!("已有激活配置，新建配置默认停用，可稍后手动激活")
            } else {
                anyhow::anyhow!("{e}")
            }
        })?;
        self.write_provider_key_on(&new_id, Some(api_key))?;
        self.sync_mark_provider_dirty()?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        if let Some(transaction) = sync_transaction {
            transaction.commit()?;
        }
        Ok(new_id)
    }

    /// 复制（duplicate）一条配置：全部字段连同 API Key 一起克隆。
    /// Key 明文只在事务内解密并立即重新密封到新 id（context 绑定新 id），
    /// 不出进程、不落日志。新配置永不激活（is_active=0）。
    /// 名称接「X 副本」起名，撞 UNIQUE 约束时自动递增序号。
    pub fn duplicate_ai_provider_config(&self, id: &str) -> Result<String> {
        let transaction = self.begin_write_transaction()?;
        let (name, provider_type, base_url, model, temperature, max_tokens, context_window): (
            String,
            String,
            String,
            String,
            f64,
            Option<i64>,
            Option<i64>,
        ) = self
            .connection
            .query_row(
                "SELECT name,provider_type,base_url,model,temperature,max_tokens,context_window
                 FROM ai_provider_configs WHERE id=?1",
                [id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .map_err(|_| anyhow::anyhow!("未找到要复制的配置（id={id}）"))?;
        let key = self.read_provider_key(id)?.unwrap_or_default();
        // 撞名自动递增：X 副本、X 副本 2、X 副本 3 …必须与 INSERT 同事务，
        // 并发复制才会被 IMMEDIATE 锁串行化。
        let mut candidate = format!("{name} 副本");
        let mut n = 2;
        loop {
            let taken: bool = self.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM ai_provider_configs WHERE name=?1)",
                [&candidate],
                |r| r.get(0),
            )?;
            if !taken {
                break;
            }
            candidate = format!("{name} 副本 {n}");
            n += 1;
        }
        let new_id = Uuid::new_v4().to_string();
        let now = chrono::Utc::now().to_rfc3339();
        self.connection.execute(
            "INSERT INTO ai_provider_configs
             (id,name,provider_type,base_url,model,api_key_source,api_key,is_active,temperature,max_tokens,context_window,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,'database',NULL,0,?6,?7,?8,?9,?9)",
            params![
                new_id,
                candidate,
                provider_type,
                base_url,
                model,
                temperature,
                max_tokens,
                context_window,
                now
            ],
        )?;
        self.write_provider_key_on(&new_id, if key.is_empty() { None } else { Some(&key) })?;
        self.sync_mark_provider_dirty()?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(new_id)
    }

    /// 把指定配置设为激活（其余全部取消激活），保证有且仅有一个激活项
    pub fn set_active_ai_provider_config(&self, id: &str) -> Result<()> {
        self.set_active_ai_provider_config_for_sync(id, true)
    }

    /// 记号：`mark_sync` 控制是否把变更纳入同步域。
    ///
    /// AI 运行时的 failover 落点（`conversation.rs` 成功后写 active）传 false：
    /// 落点写 `ai_provider_runtime_active`（本机事实，迁移 55），**不碰**
    /// `is_active`/`updated_at` —— is_active 只表达用户显式激活。此前 failover
    /// 直接改 is_active，令同一 revision_id 的 bundle 明文漂移（active_id 与
    /// failover_order 都按 is_active 导出），对端已 ack 的信封永远等不到匹配
    /// 内容，每个同步 tick 都命中 acknowledged re-seal 幂等防线且变更永不
    /// 同步。若纳入同步域，两端对话各自改 active，provider bundle 永久分叉，
    /// 每轮同步都制造新的冲突审阅（用户裁决无法收敛的真根源）。
    /// 用户在设置页的显式激活（`api/provider_config.rs`）仍传 true 同步。
    pub fn set_active_ai_provider_config_for_sync(&self, id: &str, mark_sync: bool) -> Result<()> {
        let transaction = self.begin_write_transaction()?;
        if mark_sync {
            // 用户显式激活：is_active 生效并进同步域；本机临时落点随之失效
            // （用户亲手点的才是意图，不该被 failover 落点压过）。
            self.connection.execute(
                "UPDATE ai_provider_configs SET is_active=0, updated_at=?1",
                params![chrono::Utc::now().to_rfc3339()],
            )?;
            let changed = self.connection.execute(
                "UPDATE ai_provider_configs SET is_active=1, updated_at=?1 WHERE id=?2",
                params![chrono::Utc::now().to_rfc3339(), id],
            )?;
            if changed == 0 {
                anyhow::bail!("未找到要激活的配置（id={id}）");
            }
            self.connection
                .execute("DELETE FROM ai_provider_runtime_active", [])?;
            self.sync_mark_provider_dirty()?;
        } else {
            // 运行时 failover 落点：仅写本机表，同步无从感知，明文稳定。
            let known: bool = self.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM ai_provider_configs WHERE id=?1)",
                params![id],
                |r| r.get(0),
            )?;
            if !known {
                anyhow::bail!("未找到要激活的配置（id={id}）");
            }
            self.connection.execute(
                "INSERT INTO ai_provider_runtime_active(singleton,config_id) VALUES(1,?1)
                 ON CONFLICT(singleton) DO UPDATE SET config_id=excluded.config_id",
                params![id],
            )?;
        }
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(())
    }

    /// 删除一条配置；若删除的恰是激活项，则自动把剩余第一条配置激活
    pub fn delete_ai_provider_config(&self, id: &str) -> Result<()> {
        let transaction = self.begin_write_transaction()?;
        let was_active: i64 = self.connection.query_row(
            "SELECT COUNT(*) FROM ai_provider_configs WHERE id=?1 AND is_active=1",
            params![id],
            |r| r.get(0),
        )?;
        let deleted = self
            .connection
            .execute("DELETE FROM ai_provider_configs WHERE id=?1", params![id])?;
        if deleted == 0 {
            anyhow::bail!("未找到要删除的配置（id={id}）");
        }
        if was_active > 0 {
            self.connection.execute(
                "UPDATE ai_provider_configs SET is_active=1, updated_at=?1
             WHERE id=(SELECT id FROM ai_provider_configs ORDER BY created_at ASC, id ASC LIMIT 1)",
                params![chrono::Utc::now().to_rfc3339()],
            )?;
        }
        // 运行时落点若指向被删配置，读取端排序表达式 join 不到会自然回退
        // 用户显式 is_active，但显式清掉更干净（避免幽灵落点一直占头位）。
        self.connection.execute(
            "DELETE FROM ai_provider_runtime_active WHERE config_id=?1",
            params![id],
        )?;
        self.sync_mark_provider_dirty()?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(())
    }

    pub fn active_ai_provider_config(&self) -> Result<Option<AiProviderConfig>> {
        let tx = if self.connection.is_autocommit() {
            Some(self.connection.unchecked_transaction()?)
        } else {
            None
        };
        let mut config = self.active_ai_provider_metadata()?;
        if let Some(config) = &mut config {
            let template = self
                .read_provider_key(&config.id)?
                .ok_or_else(|| anyhow::anyhow!("provider_key_missing"))?;
            config.api_key = self.resolve_secret_placeholders(&template)?;
        }
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(config)
    }

    /// Metadata-only prefill remains available while protected keys are locked.
    pub(crate) fn active_ai_provider_metadata(&self) -> Result<Option<AiProviderConfig>> {
        self.connection
        .query_row(
            "SELECT id,name,provider_type,base_url,model,api_key_source,'',is_active,temperature,max_tokens,context_window
             FROM ai_provider_configs p
             WHERE is_active=1 AND (api_key IS NOT NULL OR EXISTS(SELECT 1 FROM provider_key_secrets s WHERE s.config_id=p.id)) LIMIT 1",
            [],
            |row| {
                Ok(AiProviderConfig {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    provider_type: row.get(2)?,
                    base_url: row.get(3)?,
                    model: row.get(4)?,
                    api_key_source: row.get(5)?,
                    api_key: row.get(6)?,
                    is_active: row.get::<_, i64>(7)? != 0,
                    temperature: row.get(8)?,
                    max_tokens: row.get(9)?,
                    context_window: row.get(10)?,
                })
            },
        )
        .optional()
        .map_err(Into::into)
    }
}
