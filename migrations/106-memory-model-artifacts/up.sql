-- Preserve paid extraction and relation responses before parsing or applying.
-- These are local artifacts, never active memories or cross-device permits.
CREATE TABLE personal_memory_model_artifacts (
    id TEXT PRIMARY KEY,
    owner_id TEXT NOT NULL,
    purpose TEXT NOT NULL CHECK(purpose IN ('extraction','relations')),
    input_hash TEXT NOT NULL,
    reply_json TEXT NOT NULL CHECK(json_valid(reply_json)),
    created_at TEXT NOT NULL
);
CREATE INDEX personal_memory_model_artifacts_owner ON personal_memory_model_artifacts(owner_id,created_at);
