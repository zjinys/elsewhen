CREATE TABLE scout_evidence_requests (
 id TEXT PRIMARY KEY,
 instance_id TEXT NOT NULL,
 product_id TEXT NOT NULL,
 url TEXT NOT NULL,
 started_at INTEGER NOT NULL,
 finished_at INTEGER,
 status TEXT NOT NULL CHECK(status IN ('running','complete','partial','failed')),
 content_hash TEXT,
 response_bytes INTEGER,
 error TEXT,
 result_json TEXT
);
CREATE INDEX scout_evidence_requests_product ON scout_evidence_requests(instance_id,product_id,started_at);
