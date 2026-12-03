ALTER TABLE chat_rule_hits ADD COLUMN read_chars INTEGER NOT NULL DEFAULT 0 CHECK(read_chars>=0);
ALTER TABLE chat_rule_hits ADD COLUMN applicable_seen INTEGER NOT NULL DEFAULT 0 CHECK(applicable_seen IN (0,1));
