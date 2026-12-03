ALTER TABLE rules ADD COLUMN check_scope TEXT NOT NULL DEFAULT 'contextual'
    CHECK(check_scope IN ('contextual','always'));
