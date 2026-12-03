-- Each generated first answer gets its own check. Preserve the original observations.
CREATE TEMP TABLE old_chat_rule_pages AS SELECT * FROM chat_rule_page_evidence;
CREATE TEMP TABLE old_chat_rule_hits AS SELECT * FROM chat_rule_hits;
DROP TABLE chat_rule_page_evidence;
DROP TABLE chat_rule_hits;
CREATE TABLE chat_rule_hits (
    id TEXT PRIMARY KEY,
    rule_id TEXT NOT NULL REFERENCES rules(id) ON DELETE CASCADE,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    input_message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','applicable','excluded','gap')),
    confidence REAL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    rule_body TEXT,
    answer_message_id TEXT REFERENCES messages(id) ON DELETE CASCADE,
    rule_revision TEXT,
    read_chars INTEGER NOT NULL DEFAULT 0 CHECK(read_chars >= 0),
    applicable_seen INTEGER NOT NULL DEFAULT 0 CHECK(applicable_seen IN (0,1)),
    error TEXT,
    lease TEXT,
    lease_until TEXT
);
INSERT INTO chat_rule_hits(id,rule_id,conversation_id,input_message_id,status,confidence,created_at,updated_at,
    rule_body,answer_message_id,rule_revision,read_chars,applicable_seen)
SELECT id,rule_id,conversation_id,input_message_id,status,confidence,created_at,updated_at,
    rule_body,answer_message_id,rule_revision,read_chars,applicable_seen FROM old_chat_rule_hits;
CREATE TABLE chat_rule_page_evidence (
    hit_id TEXT NOT NULL REFERENCES chat_rule_hits(id) ON DELETE CASCADE,
    start_char INTEGER NOT NULL CHECK(start_char>=0),
    end_char INTEGER NOT NULL CHECK(end_char>=start_char),
    answer_end_char INTEGER NOT NULL CHECK(answer_end_char>=0),
    applicable INTEGER NOT NULL CHECK(applicable IN (0,1)),
    confidence REAL CHECK(confidence BETWEEN 0 AND 1),
    finding_json TEXT CHECK(finding_json IS NULL OR json_valid(finding_json)),
    PRIMARY KEY(hit_id,start_char)
);
INSERT INTO chat_rule_page_evidence SELECT * FROM old_chat_rule_pages;
DROP TABLE old_chat_rule_pages;
DROP TABLE old_chat_rule_hits;
CREATE UNIQUE INDEX chat_rule_hit_answer ON chat_rule_hits(rule_id,input_message_id,COALESCE(answer_message_id,''));
CREATE INDEX idx_chat_rule_hits_status ON chat_rule_hits(status,created_at);
CREATE INDEX idx_chat_rule_hits_answer ON chat_rule_hits(answer_message_id);
CREATE INDEX idx_chat_rule_hits_rule ON chat_rule_hits(rule_id,created_at);

CREATE TABLE chat_rule_reviews (
    answer_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    input_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    answer_hash TEXT NOT NULL,
    input_hash TEXT NOT NULL,
    rule_ids TEXT NOT NULL CHECK(json_valid(rule_ids)),
    exhaustive INTEGER NOT NULL CHECK(exhaustive IN (0,1)),
    status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','confirmed','correction','gap','stale')),
    detail TEXT,
    response_id TEXT REFERENCES messages(id) ON DELETE SET NULL,
    lease TEXT,
    lease_until TEXT
);
CREATE INDEX chat_rule_review_queue ON chat_rule_reviews(status);

-- Pin the reviewed action and arguments at its original tool dispatch.
CREATE TABLE chat_action_rule_checks (
    action_id TEXT PRIMARY KEY REFERENCES pending_actions(id) ON DELETE CASCADE,
    run_id TEXT NOT NULL REFERENCES chat_runs(id) ON DELETE CASCADE,
    action TEXT NOT NULL,
    args_json TEXT NOT NULL,
    answer_id TEXT REFERENCES chat_rule_reviews(answer_id) ON DELETE SET NULL
);
CREATE INDEX chat_action_rule_run ON chat_action_rule_checks(run_id);
ALTER TABLE chat_rule_reviews ADD COLUMN proposed_actions TEXT;
