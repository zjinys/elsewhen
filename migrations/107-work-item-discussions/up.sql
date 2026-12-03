ALTER TABLE todos ADD COLUMN discussion_page_id TEXT;
CREATE UNIQUE INDEX todos_discussion_page ON todos(discussion_page_id) WHERE discussion_page_id IS NOT NULL;
ALTER TABLE input_records ADD COLUMN todo_context TEXT;
CREATE INDEX input_task_results ON input_records(json_extract(todo_context,'$.todo_id')) WHERE source='task_result';
CREATE INDEX input_task_corrections ON input_records(json_extract(todo_context,'$.corrects_event_id')) WHERE source='task_result';
