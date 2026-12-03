-- Original evidence is recorded at screening time. Legacy hits have no verified version.
ALTER TABLE chat_rule_hits ADD COLUMN rule_body TEXT;
ALTER TABLE chat_rule_hits ADD COLUMN answer_message_id TEXT REFERENCES messages(id) ON DELETE CASCADE;
ALTER TABLE chat_rule_hits ADD COLUMN rule_revision TEXT;
