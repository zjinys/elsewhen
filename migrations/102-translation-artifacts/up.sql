-- Local generated reading artifacts. Source text and contract are immutable evidence.
CREATE TABLE translation_artifacts (
    id TEXT PRIMARY KEY,
    source_text TEXT NOT NULL,
    target_locale TEXT NOT NULL,
    contract_version INTEGER NOT NULL,
    translated_text TEXT,
    lease_owner TEXT,
    lease_until INTEGER,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);
-- Preserve every returned response, including incomplete/rejected output.
CREATE TABLE translation_attempts (
    id TEXT PRIMARY KEY,
    artifact_id TEXT NOT NULL REFERENCES translation_artifacts(id),
    response_json TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);
CREATE INDEX translation_attempts_artifact ON translation_attempts(artifact_id);
CREATE TABLE translation_parts (
    parent_id TEXT NOT NULL REFERENCES translation_artifacts(id),
    position INTEGER NOT NULL,
    child_id TEXT NOT NULL REFERENCES translation_artifacts(id),
    PRIMARY KEY(parent_id, position)
);
