CREATE TABLE personal_memory_document (
    id TEXT PRIMARY KEY CHECK(id='personal'),
    document TEXT NOT NULL CHECK(json_valid(document))
);
CREATE TRIGGER narrative_memory_insert AFTER INSERT ON personal_memory_document BEGIN
    INSERT INTO memory_sync_dirty(id) VALUES('document:personal') ON CONFLICT(id) DO NOTHING;
END;
CREATE TRIGGER narrative_memory_update AFTER UPDATE ON personal_memory_document BEGIN
    INSERT INTO memory_sync_dirty(id) VALUES('document:personal') ON CONFLICT(id) DO NOTHING;
END;
