-- Local derived index; source messages remain authoritative.
CREATE TABLE conversation_search_dirty(message_id TEXT PRIMARY KEY);
CREATE TABLE conversation_search_docs(doc INTEGER PRIMARY KEY, message_id TEXT NOT NULL, part INTEGER NOT NULL, source_version TEXT NOT NULL, start_char INTEGER NOT NULL, UNIQUE(message_id,part));
CREATE VIRTUAL TABLE conversation_fts USING fts5(body, tokenize='unicode61');
CREATE TABLE conversation_history_exclusions(source_id TEXT NOT NULL, target_id TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1 CHECK(enabled IN (0,1)), version INTEGER NOT NULL DEFAULT 1, PRIMARY KEY(source_id,target_id));
-- A revoked or time-limited legacy grant never silently becomes unrestricted.
INSERT INTO conversation_history_exclusions(source_id,target_id,version)
 SELECT source_id,target_id,version FROM personal_memory_grants WHERE enabled=0 OR expires_at IS NOT NULL;
DROP TABLE personal_memory_grants;
CREATE TRIGGER conversation_search_insert AFTER INSERT ON messages BEGIN
 INSERT OR IGNORE INTO conversation_search_dirty VALUES(NEW.id);
END;
CREATE TRIGGER conversation_search_update AFTER UPDATE ON messages BEGIN
 INSERT OR IGNORE INTO conversation_search_dirty VALUES(OLD.id);
 INSERT OR IGNORE INTO conversation_search_dirty VALUES(NEW.id);
END;
CREATE TRIGGER conversation_search_delete AFTER DELETE ON messages BEGIN
 INSERT OR IGNORE INTO conversation_search_dirty VALUES(OLD.id);
END;
INSERT INTO conversation_search_dirty SELECT id FROM messages;
CREATE TABLE conversation_topics (
 doc INTEGER PRIMARY KEY, message_id TEXT NOT NULL, source_version TEXT NOT NULL,
 start_char INTEGER NOT NULL, end_char INTEGER NOT NULL, body_json TEXT NOT NULL,
 created_at TEXT NOT NULL
);
CREATE VIRTUAL TABLE conversation_topic_fts USING fts5(body, tokenize='unicode61');
CREATE TABLE conversation_topic_artifacts (
 id TEXT PRIMARY KEY, message_id TEXT NOT NULL, source_version TEXT NOT NULL,
 start_char INTEGER NOT NULL, reply_json TEXT NOT NULL, created_at TEXT NOT NULL
);
CREATE TRIGGER conversation_topic_invalidate_update AFTER UPDATE ON messages BEGIN
 DELETE FROM conversation_topic_fts WHERE rowid IN (SELECT doc FROM conversation_topics WHERE message_id=OLD.id);
 DELETE FROM conversation_topics WHERE message_id=OLD.id;
END;
CREATE TRIGGER conversation_topic_invalidate_delete AFTER DELETE ON messages BEGIN
 DELETE FROM conversation_topic_fts WHERE rowid IN (SELECT doc FROM conversation_topics WHERE message_id=OLD.id);
 DELETE FROM conversation_topics WHERE message_id=OLD.id;
END;
