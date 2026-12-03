ALTER TABLE conversation_page_marks ADD COLUMN revision INTEGER NOT NULL DEFAULT 0;
ALTER TABLE conversation_page_marks ADD COLUMN revoked INTEGER NOT NULL DEFAULT 0 CHECK(revoked IN (0,1));
ALTER TABLE chat_summary_nodes ADD COLUMN protected_json TEXT NOT NULL DEFAULT '[]';

CREATE TABLE context_budget_settings (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    trigger_percent INTEGER CHECK(trigger_percent BETWEEN 1 AND 90),
    history_target INTEGER CHECK(history_target>0),
    tool_result_limit INTEGER CHECK(tool_result_limit>0)
);
INSERT INTO context_budget_settings(singleton) VALUES(1);

CREATE TABLE chat_tool_exchanges (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    run_id TEXT REFERENCES chat_runs(id) ON DELETE CASCADE,
    request_id TEXT,
    call_id TEXT NOT NULL,
    call_json TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('started','succeeded','failed')),
    result_json TEXT,
    result_hash TEXT,
    created_at TEXT NOT NULL,
    finished_at TEXT
);
CREATE INDEX chat_tool_exchanges_order ON chat_tool_exchanges(conversation_id,created_at,id);

CREATE TABLE chat_tool_checkpoints (
    run_id TEXT PRIMARY KEY REFERENCES chat_runs(id) ON DELETE CASCADE,
    summary_node_id TEXT NOT NULL REFERENCES chat_summary_nodes(id),
    revision INTEGER NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE chat_evidence_dependencies (
    artifact_kind TEXT NOT NULL CHECK(artifact_kind IN ('message','exchange','summary','request')),
    artifact_id TEXT NOT NULL,
    page_id TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    knowledge_epoch INTEGER NOT NULL,
    PRIMARY KEY(artifact_kind,artifact_id,page_id)
);

CREATE TABLE chat_compaction_attempts (
    basis TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    status TEXT NOT NULL CHECK(status IN ('running','completed','no_gain','failed')),
    retry_after TEXT,
    owner TEXT,
    provider_basis TEXT,
    physical_requests INTEGER NOT NULL DEFAULT 0,
    reserved_tokens INTEGER NOT NULL DEFAULT 0,
    prompt_tokens INTEGER,
    completion_tokens INTEGER,
    cached_tokens INTEGER,
    metrics_json TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE ai_provider_capabilities (
    provider_id TEXT PRIMARY KEY REFERENCES ai_provider_configs(id) ON DELETE CASCADE,
    basis TEXT NOT NULL,
    context_window INTEGER,
    input_limit INTEGER,
    output_limit INTEGER,
    reasoning_in_output INTEGER,
    source TEXT NOT NULL,
    reference TEXT NOT NULL,
    verified_at TEXT NOT NULL,
    expires_at TEXT NOT NULL
);
CREATE TRIGGER provider_capabilities_insert_token AFTER INSERT ON ai_provider_capabilities
BEGIN UPDATE provider_edit_tokens SET token=lower(hex(randomblob(16))) WHERE config_id=NEW.provider_id; END;
CREATE TRIGGER provider_capabilities_update_token AFTER UPDATE ON ai_provider_capabilities
BEGIN UPDATE provider_edit_tokens SET token=lower(hex(randomblob(16))) WHERE config_id=NEW.provider_id; END;
CREATE TRIGGER provider_capabilities_delete_token AFTER DELETE ON ai_provider_capabilities
BEGIN UPDATE provider_edit_tokens SET token=lower(hex(randomblob(16))) WHERE config_id=OLD.provider_id; END;

CREATE TABLE ai_request_diagnostics (
    id TEXT PRIMARY KEY,
    execution_id TEXT NOT NULL,
    run_id TEXT,
    provider_id TEXT NOT NULL,
    model TEXT NOT NULL,
    status TEXT NOT NULL,
    error_kind TEXT,
    started_at INTEGER NOT NULL,
    lease_until INTEGER NOT NULL,
    finished_at INTEGER
);
CREATE INDEX ai_request_diagnostics_provider_time ON ai_request_diagnostics(provider_id,started_at);
CREATE INDEX ai_request_diagnostics_execution ON ai_request_diagnostics(execution_id);
CREATE TABLE ai_request_attempts (
    request_id TEXT NOT NULL REFERENCES ai_request_diagnostics(id) ON DELETE CASCADE,
    attempt INTEGER NOT NULL,
    trigger TEXT NOT NULL,
    budget_json TEXT NOT NULL,
    status TEXT NOT NULL,
    usage_json TEXT,
    PRIMARY KEY(request_id,attempt)
);
