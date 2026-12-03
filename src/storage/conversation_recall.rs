//! Rebuildable, chunked lexical index. Never used as an authority for originals.
use super::Store;
use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

pub(crate) const PART_CHARS: usize = 1200;

/// History access deliberately ignores the current validity of a goal or page.
/// Claim exclusion is an injection preference, not withdrawal of chat originals.
pub(crate) fn readable(store: &Store, source: &str, target: &str) -> Result<bool> {
    for id in [source, target] {
        if !store.get_conversation(id)?.is_some_and(|c| !c.archived) {
            return Ok(false);
        }
    }
    if source != target {
        let excluded: bool = store.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM conversation_history_exclusions WHERE enabled=1 AND source_id=?1 AND target_id IN (?2,'*'))",
            params![source, target], |r| r.get(0))?;
        if excluded {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn message_readable(store: &Store, id: &str) -> Result<bool> {
    crate::ai::memory::history::source_eligible(store, id)
}

impl Store {
    /// SQL triggers keep the queue durable across local writes, sync and deletion.
    /// A single oversized original is chunked, rather than silently truncated.
    pub(crate) fn refresh_conversation_search_batch(&self) -> Result<bool> {
        let dirty: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM conversation_search_dirty)",
            [],
            |r| r.get(0),
        )?;
        if !dirty {
            return Ok(true);
        }
        if !self.connection.is_autocommit() {
            return Ok(false);
        }
        let tx = rusqlite::Transaction::new_unchecked(
            &self.connection,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let ids = self
            .connection
            .prepare(
                "SELECT message_id FROM conversation_search_dirty ORDER BY message_id LIMIT 32",
            )?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut processed_chars = 0;
        for id in ids {
            let docs = self
                .connection
                .prepare("SELECT doc FROM conversation_search_docs WHERE message_id=?1")?
                .query_map([&id], |r| r.get::<_, i64>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for doc in docs {
                self.connection
                    .execute("DELETE FROM conversation_topic_fts WHERE rowid=?1", [doc])?;
                self.connection
                    .execute("DELETE FROM conversation_topics WHERE doc=?1", [doc])?;
                self.connection
                    .execute("DELETE FROM conversation_fts WHERE rowid=?1", [doc])?;
            }
            self.connection.execute(
                "DELETE FROM conversation_search_docs WHERE message_id=?1",
                [&id],
            )?;
            let row = self
                .connection
                .query_row(
                    "SELECT content FROM messages WHERE id=?1 AND role IN ('user','assistant')",
                    [&id],
                    |r| r.get::<_, String>(0),
                )
                .optional()?;
            if let Some(content) = row {
                let version = super::knowledge::content_hash(&content);
                let chars: Vec<char> = content.chars().collect();
                processed_chars += chars.len();
                for (part, chunk) in chars.chunks(PART_CHARS).enumerate() {
                    // Overlap at the boundary preserves bigrams crossing chunks.
                    let start = (part * PART_CHARS).saturating_sub(1);
                    let end = part * PART_CHARS + chunk.len();
                    let text: String = chars[start..end].iter().collect();
                    self.connection.execute("INSERT INTO conversation_search_docs(message_id,part,source_version,start_char) VALUES(?1,?2,?3,?4)",params![id,part as i64,version,start as i64])?;
                    let doc = self.connection.last_insert_rowid();
                    self.connection.execute(
                        "INSERT INTO conversation_fts(rowid,body) VALUES(?1,?2)",
                        params![doc, super::wiki::search::tokens(&text)],
                    )?;
                }
            }
            self.connection.execute(
                "DELETE FROM conversation_search_dirty WHERE message_id=?1",
                [&id],
            )?;
            if processed_chars >= 128_000 {
                break;
            }
        }
        tx.commit()?;
        Ok(!self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM conversation_search_dirty)",
            [],
            |r| r.get::<_, bool>(0),
        )?)
    }

    pub(crate) fn conversation_search_coverage(&self) -> Result<Value> {
        let pending: i64 = self.connection.query_row(
            "SELECT COUNT(*) FROM conversation_search_dirty",
            [],
            |r| r.get(0),
        )?;
        let indexed: i64 = self.connection.query_row(
            "SELECT COUNT(DISTINCT message_id) FROM conversation_search_docs",
            [],
            |r| r.get(0),
        )?;
        Ok(
            json!({"kind":"original_messages_lexical_index", "pending_messages":pending,"indexed_messages":indexed,
            "complete":pending==0,"note":"No match does not prove a topic was never discussed. This is lexical search, not semantic coverage."}),
        )
    }

    pub(crate) fn rebuild_conversation_search(&self) -> Result<()> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.connection,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        self.connection
            .execute("DELETE FROM conversation_topic_fts", [])?;
        self.connection
            .execute("DELETE FROM conversation_topics", [])?;
        self.connection
            .execute("DELETE FROM conversation_fts", [])?;
        self.connection
            .execute("DELETE FROM conversation_search_docs", [])?;
        self.connection.execute(
            "INSERT OR IGNORE INTO conversation_search_dirty SELECT id FROM messages",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }
}

pub(crate) fn current_state(store: &Store, id: &str) -> Result<Value> {
    let c = store
        .get_conversation(id)?
        .ok_or_else(|| anyhow::anyhow!("conversation_unavailable"))?;
    let goal: Option<String> = if let Some(id) = &c.goal_id {
        store
            .connection
            .query_row("SELECT status FROM goals WHERE id=?1", [id], |r| r.get(0))
            .optional()?
    } else {
        None
    };
    let page = if let Some(slug) = &c.wiki_page_slug {
        store
            .get_wiki_page(slug)?
            .map(|p| json!({"slug":p.slug,"status":p.status,"opinion":p.opinion}))
    } else {
        None
    };
    Ok(
        json!({"conversation_title":c.title,"goal_id":c.goal_id,"goal_status":goal,"wiki_page":page,
        "read_at":chrono::Utc::now().to_rfc3339(),"applicability":"unknown_without_current_evidence"}),
    )
}

pub(crate) fn validate_time(value: Option<&Value>) -> Result<Option<String>> {
    value
        .map(|v| {
            let text = v
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("time_requires_RFC3339_timezone"))?;
            let time = chrono::DateTime::parse_from_rfc3339(text)?;
            ensure!(text.len() <= 64, "time_invalid");
            Ok(time.with_timezone(&chrono::Utc).to_rfc3339())
        })
        .transpose()
}

pub(crate) fn phrase(term: &str) -> Option<String> {
    super::wiki::search::phrase(term)
}

pub(crate) fn tokens(text: &str) -> String {
    super::wiki::search::tokens(text)
}
