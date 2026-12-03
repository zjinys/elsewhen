CREATE TABLE wiki_directory_version (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    version INTEGER NOT NULL
);
INSERT INTO wiki_directory_version VALUES(1,0);
CREATE TRIGGER wiki_directory_insert AFTER INSERT ON wiki_pages BEGIN
    UPDATE wiki_directory_version SET version=version+1;
END;
CREATE TRIGGER wiki_directory_remove AFTER DELETE ON wiki_pages BEGIN
    UPDATE wiki_directory_version SET version=version+1;
END;
CREATE TRIGGER wiki_directory_edit AFTER UPDATE OF title,slug,kind,area,status,summary,updated_at ON wiki_pages BEGIN
    UPDATE wiki_directory_version SET version=version+1;
END;
