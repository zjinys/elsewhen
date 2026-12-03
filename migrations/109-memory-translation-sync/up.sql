-- Durable capture markers; runtime leases and use receipts remain device-local.
CREATE TABLE memory_sync_dirty (id TEXT PRIMARY KEY);
CREATE TABLE translation_sync_dirty (id TEXT PRIMARY KEY);
CREATE TRIGGER personal_memory_claims_sync_insert AFTER INSERT ON personal_memory_claims BEGIN INSERT INTO memory_sync_dirty SELECT 'claim:'||NEW.id WHERE NOT EXISTS(SELECT 1 FROM memory_sync_dirty WHERE id='claim:'||NEW.id); END;
CREATE TRIGGER personal_memory_claims_sync_update AFTER UPDATE ON personal_memory_claims BEGIN INSERT INTO memory_sync_dirty SELECT 'claim:'||NEW.id WHERE NOT EXISTS(SELECT 1 FROM memory_sync_dirty WHERE id='claim:'||NEW.id); END;
CREATE TRIGGER personal_memory_claims_sync_delete AFTER DELETE ON personal_memory_claims BEGIN INSERT INTO memory_sync_dirty SELECT 'claim:'||OLD.id WHERE NOT EXISTS(SELECT 1 FROM memory_sync_dirty WHERE id='claim:'||OLD.id); END;
CREATE TRIGGER personal_memory_policy_sync_insert AFTER INSERT ON personal_memory_policy BEGIN INSERT INTO memory_sync_dirty SELECT 'policy:'||NEW.key WHERE NOT EXISTS(SELECT 1 FROM memory_sync_dirty WHERE id='policy:'||NEW.key); END;
CREATE TRIGGER personal_memory_policy_sync_update AFTER UPDATE ON personal_memory_policy BEGIN INSERT INTO memory_sync_dirty SELECT 'policy:'||NEW.key WHERE NOT EXISTS(SELECT 1 FROM memory_sync_dirty WHERE id='policy:'||NEW.key); END;
CREATE TRIGGER personal_memory_policy_sync_delete AFTER DELETE ON personal_memory_policy BEGIN INSERT INTO memory_sync_dirty SELECT 'policy:'||OLD.key WHERE NOT EXISTS(SELECT 1 FROM memory_sync_dirty WHERE id='policy:'||OLD.key); END;
CREATE TRIGGER personal_memory_goal_links_sync_insert AFTER INSERT ON personal_memory_goal_links WHEN NEW.claim_id IS NOT NULL BEGIN INSERT INTO memory_sync_dirty SELECT 'claim:'||NEW.claim_id WHERE NOT EXISTS(SELECT 1 FROM memory_sync_dirty WHERE id='claim:'||NEW.claim_id); END;
CREATE TRIGGER personal_memory_decisions_sync_insert AFTER INSERT ON personal_memory_decisions WHEN NEW.claim_id IS NOT NULL BEGIN INSERT INTO memory_sync_dirty SELECT 'claim:'||NEW.claim_id WHERE NOT EXISTS(SELECT 1 FROM memory_sync_dirty WHERE id='claim:'||NEW.claim_id); END;
CREATE TRIGGER personal_memory_goal_links_sync_update AFTER UPDATE ON personal_memory_goal_links WHEN NEW.claim_id IS NOT NULL BEGIN INSERT INTO memory_sync_dirty SELECT 'claim:'||NEW.claim_id WHERE NOT EXISTS(SELECT 1 FROM memory_sync_dirty WHERE id='claim:'||NEW.claim_id); END;
CREATE TRIGGER personal_memory_decisions_sync_update AFTER UPDATE ON personal_memory_decisions WHEN NEW.claim_id IS NOT NULL BEGIN INSERT INTO memory_sync_dirty SELECT 'claim:'||NEW.claim_id WHERE NOT EXISTS(SELECT 1 FROM memory_sync_dirty WHERE id='claim:'||NEW.claim_id); END;
CREATE TRIGGER personal_memory_goal_links_sync_delete AFTER DELETE ON personal_memory_goal_links WHEN OLD.claim_id IS NOT NULL BEGIN INSERT INTO memory_sync_dirty SELECT 'claim:'||OLD.claim_id WHERE NOT EXISTS(SELECT 1 FROM memory_sync_dirty WHERE id='claim:'||OLD.claim_id); END;
CREATE TRIGGER personal_memory_decisions_sync_delete AFTER DELETE ON personal_memory_decisions WHEN OLD.claim_id IS NOT NULL BEGIN INSERT INTO memory_sync_dirty SELECT 'claim:'||OLD.claim_id WHERE NOT EXISTS(SELECT 1 FROM memory_sync_dirty WHERE id='claim:'||OLD.claim_id); END;
INSERT INTO memory_sync_dirty SELECT 'claim:'||id FROM personal_memory_claims;
INSERT INTO memory_sync_dirty SELECT 'policy:'||key FROM personal_memory_policy;
CREATE TRIGGER translation_artifacts_sync_insert AFTER INSERT ON translation_artifacts WHEN NEW.translated_text IS NOT NULL BEGIN INSERT INTO translation_sync_dirty SELECT NEW.id WHERE NOT EXISTS(SELECT 1 FROM translation_sync_dirty WHERE id=NEW.id); END;
CREATE TRIGGER translation_artifacts_sync_update AFTER UPDATE ON translation_artifacts WHEN NEW.translated_text IS NOT NULL BEGIN INSERT INTO translation_sync_dirty SELECT NEW.id WHERE NOT EXISTS(SELECT 1 FROM translation_sync_dirty WHERE id=NEW.id); END;
INSERT INTO translation_sync_dirty SELECT id FROM translation_artifacts WHERE translated_text IS NOT NULL;
CREATE TABLE scout_analysis_responses (
 id TEXT PRIMARY KEY,
 job_id TEXT NOT NULL,
 study_slug TEXT NOT NULL,
 basis_token TEXT NOT NULL,
 response_json TEXT NOT NULL,
 created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);
CREATE INDEX scout_analysis_responses_job ON scout_analysis_responses(job_id);
ALTER TABLE translation_artifacts ADD COLUMN glossary_json TEXT NOT NULL DEFAULT '[]';
