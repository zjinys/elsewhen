-- Scout 周报（方向稿 2026-11-17 §3）：本机管道产物，不进同步快照。
-- stats_json 是确定性分桶统计（含证据标题与 finding id，镜像清空后仍可读）；
-- verdicts_json 为 NULL 表示模型尚未给出判断，统计照常可读。
CREATE TABLE scout_weekly_reports (
 id TEXT PRIMARY KEY, instance_id TEXT NOT NULL, week_end TEXT NOT NULL,
 window_start TEXT NOT NULL, window_end TEXT NOT NULL,
 algorithm TEXT NOT NULL, stats_json TEXT NOT NULL,
 verdicts_json TEXT, model TEXT, prompt_tokens INTEGER, completion_tokens INTEGER,
 attempts INTEGER NOT NULL DEFAULT 0, retry_after INTEGER NOT NULL DEFAULT 0,
 owner TEXT, lease_until INTEGER NOT NULL DEFAULT 0, error TEXT,
 created_at TEXT NOT NULL DEFAULT (datetime('now')), judged_at TEXT,
 UNIQUE(instance_id, week_end)
);
