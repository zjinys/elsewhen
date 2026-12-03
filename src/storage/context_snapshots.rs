//! 可重建的会话上下文快照；只保存裁剪状态和版本，不保存 provider 请求。
use super::*;
use rusqlite::OptionalExtension;

#[derive(Debug, Clone)]
pub(crate) struct ContextSnapshot {
    pub version: i64,
    pub boundary_message_id: Option<String>,
    pub state_json: String,
    pub updated_at: String,
}

impl Store {
    pub(crate) fn save_context_snapshot(
        &self,
        conversation_id: &str,
        version: i64,
        boundary_message_id: Option<&str>,
        state_json: &str,
    ) -> Result<()> {
        anyhow::ensure!(
            version >= 0 && !state_json.trim().is_empty(),
            "invalid_context_snapshot"
        );
        self.connection.execute(
            "INSERT INTO conversation_context_snapshots(conversation_id,snapshot_version,boundary_message_id,state_json,updated_at) VALUES (?1,?2,?3,?4,?5) ON CONFLICT(conversation_id) DO UPDATE SET snapshot_version=excluded.snapshot_version,boundary_message_id=excluded.boundary_message_id,state_json=excluded.state_json,updated_at=excluded.updated_at",
            rusqlite::params![conversation_id, version, boundary_message_id, state_json, chrono::Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub(crate) fn context_snapshot(
        &self,
        conversation_id: &str,
    ) -> Result<Option<ContextSnapshot>> {
        Ok(self.connection.query_row(
            "SELECT snapshot_version,boundary_message_id,state_json,updated_at FROM conversation_context_snapshots WHERE conversation_id=?1",
            [conversation_id],
            |row| Ok(ContextSnapshot { version: row.get(0)?, boundary_message_id: row.get(1)?, state_json: row.get(2)?, updated_at: row.get(3)? }),
        ).optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_round_trips_rebuildable_state() {
        let path =
            std::env::temp_dir().join(format!("elsewhen-context-{}.db", uuid::Uuid::new_v4()));
        let store = Store::open(&path).unwrap();
        store
            .save_context_snapshot(
                "conversation",
                2,
                Some("input"),
                r#"{"failed_run_isolation":true}"#,
            )
            .unwrap();
        let reopened = Store::open(&path).unwrap();
        let snapshot = reopened.context_snapshot("conversation").unwrap().unwrap();
        assert_eq!(snapshot.version, 2);
        assert_eq!(snapshot.boundary_message_id.as_deref(), Some("input"));
        assert!(snapshot.state_json.contains("failed_run_isolation"));
        let _ = std::fs::remove_file(path);
    }
}
