CREATE TABLE conversation_context_snapshots (
    conversation_id TEXT PRIMARY KEY,
    snapshot_version INTEGER NOT NULL,
    boundary_message_id TEXT,
    state_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
