ALTER TABLE chat_rule_hits ADD COLUMN page_failures INTEGER NOT NULL DEFAULT 0 CHECK(page_failures >= 0);
ALTER TABLE chat_rule_hits ADD COLUMN retry_after TEXT;
