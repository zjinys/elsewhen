//! 数据库 schema 的引导与版本化迁移。
//!
//! 迁移正文按 `rusqlite_migration` 官方约定放在仓库根的 [`migrations/`](../../migrations)：
//! 每个版本一个子目录 `{序号}-{名字}/up.sql`。序号是**从 1 开始的连续整数**
//! （crate 内部用 `id - 1` 去索引数组，跳号或重号会直接报错），执行顺序由序号
//! 决定而非文件名排序，所以不要求补零对齐。需要回滚时同目录下再加 `down.sql`，
//! 本仓库不需要。
//!
//! 整个目录用 `include_dir!` 在编译期嵌进二进制，再交给
//! `Migrations::from_directory` 扫描——运行时不依赖磁盘上的 `migrations/`，
//! 六种安装包不用多带一份资源文件。迁移正文也不放 Rust 源码里：`goals` 那条
//! 一度写成内联 `const GOALS_V2: &str`，于是 SQL、解释它为什么这么写的注释、
//! 以及触发器里那个上限字面量被拆在三个地方，改一处要同时看两个文件。
//!
//! **`01-baseline/up.sql` 是冻结的基线**，只作为版本 1 应用一次，之后不得再改：
//! `to_latest` 对任何 `user_version >= 1` 的库都会跳过它，所以改它对已有库
//! 完全无效——新库会带上改动，老库静默缺表缺列且不报任何错。
//! 后续一切 schema 变更都是新建 `migrations/{下一个序号}-{名字}/up.sql`。
//!
//! 基线里有一行 `CREATE TABLE schema_migrations`，那是旧迁移链的版本记录，现在
//! 已无人读写，由 `03-drop-legacy-migrations` 删掉。留着不动是因为基线冻结；
//! 这也正是「只追加、不改历史」的用处——新库走完 v1 建、v3 删，与老库终态一致。
//!
//! 版本的唯一真源是 `PRAGMA user_version`，也就是文件头第 60 字节起的 4 个字节。
//! 库里没有第二张表在记版本。

use anyhow::Result;
use include_dir::{Dir, include_dir};
use rusqlite::Connection;
use rusqlite_migration::Migrations;

/// `migrations/` 整个目录，编译期嵌入二进制。
///
/// 用 `$CARGO_MANIFEST_DIR` 而非 `../../`：`include_dir!` 里相对路径的基准是
/// **调用处所在文件**，而 `env!` 的基准是 crate 根，不会因源文件挪位置而失效。
static MIGRATION_DIR: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/migrations");

/// 触发器拒绝写入时使用的标识，存储层据此把错误翻成人话。
pub(crate) const ACTIVE_GOAL_LIMIT_REACHED: &str = "active_goal_limit_reached";

/// 按官方约定从 `migrations/` 组装迁移集。
///
/// 返回 `Result` 而不是常量：`from_directory` 会校验目录结构（缺 `up.sql`、
/// 序号跳号或重号都在这里报错）。这是 crate 给的结构性防线，绕开它自己维护
/// 一张登记表，就等于把「新增文件忘了登记 → 版本静默不执行」请回来。
fn migrations() -> Result<Migrations<'static>> {
    Ok(Migrations::from_directory(&MIGRATION_DIR)?)
}

pub(crate) fn repair_known_schema_drift(connection: &mut Connection) -> Result<()> {
    let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version == 74 {
        // An early v74 was already installed before its SQL gained this
        // column. Repair only that known historical drift; never replace the
        // table, reset jobs or overwrite an existing generation counter.
        let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let present: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('analysis_jobs') WHERE name='prompt_generation')",
            [], |row| row.get(0))?;
        if !present {
            tx.execute_batch("ALTER TABLE analysis_jobs ADD COLUMN prompt_generation INTEGER NOT NULL DEFAULT 0 CHECK(prompt_generation>=0);")?;
        }
        tx.commit()?;
    }
    if version >= 97 {
        // An early v97 was already applied before `attempts` and `error` were
        // added to `knowledge_synthesis_checkpoints`. Repair that drift
        // idempotently without touching existing checkpoint rows.
        let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let has_attempts: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('knowledge_synthesis_checkpoints') WHERE name='attempts')",
            [],
            |row| row.get(0),
        )?;
        if !has_attempts {
            tx.execute_batch(
                "ALTER TABLE knowledge_synthesis_checkpoints ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        let has_error: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('knowledge_synthesis_checkpoints') WHERE name='error')",
            [],
            |row| row.get(0),
        )?;
        if !has_error {
            tx.execute_batch("ALTER TABLE knowledge_synthesis_checkpoints ADD COLUMN error TEXT;")?;
        }
        tx.commit()?;
    }
    if version >= 108 {
        let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let has_enabled: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('conversation_history_exclusions') WHERE name='enabled')",
            [],
            |row| row.get(0),
        )?;
        if !has_enabled {
            tx.execute_batch(
                "ALTER TABLE conversation_history_exclusions ADD COLUMN enabled INTEGER NOT NULL DEFAULT 1 CHECK(enabled IN (0,1));",
            )?;
        }
        tx.commit()?;
    }
    if version >= 109 {
        let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let has_glossary: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('translation_artifacts') WHERE name='glossary_json')",
            [],
            |row| row.get(0),
        )?;
        if !has_glossary {
            tx.execute_batch(
                "ALTER TABLE translation_artifacts ADD COLUMN glossary_json TEXT NOT NULL DEFAULT '[]';",
            )?;
        }
        tx.commit()?;
    }
    if version >= 111 {
        let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for (name, definition) in [
            ("owner", "TEXT"),
            ("provider_basis", "TEXT"),
            ("physical_requests", "INTEGER NOT NULL DEFAULT 0"),
            ("reserved_tokens", "INTEGER NOT NULL DEFAULT 0"),
            ("prompt_tokens", "INTEGER"),
            ("completion_tokens", "INTEGER"),
            ("cached_tokens", "INTEGER"),
            ("metrics_json", "TEXT"),
        ] {
            let present: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('chat_compaction_attempts') WHERE name=?1)",
                [name],
                |row| row.get(0),
            )?;
            if !present {
                tx.execute_batch(&format!(
                    "ALTER TABLE chat_compaction_attempts ADD COLUMN {name} {definition};"
                ))?;
            }
        }
        for (table, name, definition) in [
            (
                "conversation_page_marks",
                "revoked",
                "INTEGER NOT NULL DEFAULT 0 CHECK(revoked IN (0,1))",
            ),
            (
                "chat_summary_nodes",
                "protected_json",
                "TEXT NOT NULL DEFAULT '[]'",
            ),
        ] {
            let present: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
                [table, name],
                |row| row.get(0),
            )?;
            if !present {
                tx.execute_batch(&format!(
                    "ALTER TABLE {table} ADD COLUMN {name} {definition};"
                ))?;
            }
        }
        tx.commit()?;
    }
    Ok(())
}

pub(crate) fn initialize(connection: &mut Connection) -> Result<()> {
    crate::storage::knowledge_language::register_connection_capability(connection)?;
    repair_known_schema_drift(connection)?;
    migrations()?.to_latest(connection)?;
    Ok(())
}

/// 代码期望的最新 schema 版本（迁移目录的最大序号）。
/// 后台路径用它判断库是否待升级：版本落后就跳过本轮工作，
/// 绝不在后台补跑迁移——启动写入只属于前台初始化路径。
pub(crate) fn latest_version() -> Result<i64> {
    // Directory discovery validates the sequence without executing SQL. This
    // runs for every background connection; never replay the full migration
    // history in a throwaway database just to obtain the version number.
    let _ = migrations()?;
    Ok(MIGRATION_DIR.dirs().count() as i64)
}

#[cfg(test)]
pub(crate) fn initialize_test_version(connection: &mut Connection, version: usize) -> Result<()> {
    crate::storage::knowledge_language::register_connection_capability(connection)?;
    migrations()?.to_version(connection, version)?;
    Ok(())
}

#[cfg(test)]
#[cfg(test)]
#[path = "new_migrations_tests.rs"]
mod tests;
