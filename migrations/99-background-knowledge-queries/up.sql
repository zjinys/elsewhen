CREATE TABLE chat_background_tasks (
 id TEXT PRIMARY KEY,
 conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
 trigger_message_id TEXT NOT NULL UNIQUE REFERENCES messages(id) ON DELETE CASCADE,
 acceptance_run_id TEXT NOT NULL REFERENCES chat_runs(id) ON DELETE CASCADE,
 task_kind TEXT NOT NULL DEFAULT 'knowledge_query' CHECK(task_kind='knowledge_query'),
 question TEXT NOT NULL,
 title TEXT NOT NULL,
 status TEXT NOT NULL CHECK(status IN ('queued','running','cancelling','pending_delivery','completed','failed','cancelled','interrupted')),
 phase TEXT NOT NULL DEFAULT 'queued',
 progress_json TEXT NOT NULL DEFAULT '{}',
 result_page_slug TEXT,
 result_message_id TEXT REFERENCES messages(id) ON DELETE SET NULL,
 pending_message TEXT,
 executor_id TEXT,
 lease_until TEXT,
 error_kind TEXT,
 error_text TEXT,
 created_at TEXT NOT NULL,
 started_at TEXT,
 finished_at TEXT,
 seen_at TEXT
);
CREATE UNIQUE INDEX chat_background_single_worker ON chat_background_tasks((1)) WHERE status IN ('running','cancelling');
CREATE INDEX chat_background_fifo ON chat_background_tasks(status,created_at,id);
