ALTER TABLE chat_rule_page_evidence ADD COLUMN finding_json TEXT CHECK(finding_json IS NULL OR json_valid(finding_json));
