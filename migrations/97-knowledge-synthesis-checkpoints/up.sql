CREATE TABLE knowledge_synthesis_checkpoints (
    task_key TEXT NOT NULL,
    node_key TEXT NOT NULL,
    node_type TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    payload TEXT NOT NULL,
    status TEXT NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    error TEXT,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (task_key, node_key)
);
CREATE INDEX knowledge_synthesis_checkpoints_status
    ON knowledge_synthesis_checkpoints(task_key, status);
