CREATE TABLE IF NOT EXISTS context_budget_settings (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    trigger_percent INTEGER CHECK(trigger_percent BETWEEN 1 AND 90),
    history_target INTEGER CHECK(history_target>0),
    tool_result_limit INTEGER CHECK(tool_result_limit>0)
);
INSERT INTO context_budget_settings(singleton) VALUES(1) ON CONFLICT(singleton) DO NOTHING;

CREATE TABLE IF NOT EXISTS ai_provider_capabilities (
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
CREATE TRIGGER IF NOT EXISTS provider_capabilities_insert_token AFTER INSERT ON ai_provider_capabilities
BEGIN UPDATE provider_edit_tokens SET token=lower(hex(randomblob(16))) WHERE config_id=NEW.provider_id; END;
CREATE TRIGGER IF NOT EXISTS provider_capabilities_update_token AFTER UPDATE ON ai_provider_capabilities
BEGIN UPDATE provider_edit_tokens SET token=lower(hex(randomblob(16))) WHERE config_id=NEW.provider_id; END;
CREATE TRIGGER IF NOT EXISTS provider_capabilities_delete_token AFTER DELETE ON ai_provider_capabilities
BEGIN UPDATE provider_edit_tokens SET token=lower(hex(randomblob(16))) WHERE config_id=OLD.provider_id; END;

CREATE TABLE IF NOT EXISTS ai_request_diagnostics (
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
CREATE INDEX IF NOT EXISTS ai_request_diagnostics_provider_time ON ai_request_diagnostics(provider_id,started_at);
CREATE INDEX IF NOT EXISTS ai_request_diagnostics_execution ON ai_request_diagnostics(execution_id);
CREATE TABLE IF NOT EXISTS ai_request_attempts (
    request_id TEXT NOT NULL REFERENCES ai_request_diagnostics(id) ON DELETE CASCADE,
    attempt INTEGER NOT NULL,
    trigger TEXT NOT NULL,
    budget_json TEXT NOT NULL,
    status TEXT NOT NULL,
    usage_json TEXT,
    PRIMARY KEY(request_id,attempt)
);
