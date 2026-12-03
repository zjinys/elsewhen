//! 快照载荷 schema：版本常量、记录枚举与导出查询。

use super::*;

/// 快照载荷 schema 代际。v1 缺 wiki/待办/目标/规则与 head 种类（§29 的缺口），
/// 与 v2 记录格式互不兼容：接收端只认当前代（跨代 = 显式隔离，不猜测）。
/// 快照目录段只携带登记过的目录（fail-closed 的目录版覆盖门禁）：
/// 数据目录里其它任何内容（本地索引、私钥、缓存）永远不会被枚举外发。
/// rel 合法性（rel_is_valid）已把路径钉死在 tweet_images/<digits>/ 下。
pub(crate) const SNAPSHOT_CARRIED_DIRS: &[&str] = &["tweet_images"];

/// v3：新增 Record::WikiAsset（图片字节随快照携带）。新增 serde 变体后旧端
/// 标签分发失败会整份拒收，所以跨 v2/v3 隔离是真实的、必须显式 bump——
/// 与「wire 枚举加变体不 bump」不同（那边是 append-only 可被旧端忽略）。
/// v5：新增 Record::McpServer（迁移 48 平台标签方案的同步面）。
/// v6：新增 Record::KnowledgeSource（摘录孵化闭环）：负知识（identity +
/// opinion + reject_reason）跨设备可见——「你否定过这条来源」的提示
/// 必须在新设备上仍然成立。
/// v7：新增 Record::HabitNudge（习惯主动问候计划）；消息记录同时携带
/// kind/ref，旧消息缺省仍按 chat 解释。
/// v8：新增 Record::HabitPageLink（习惯页与问候计划的关联，迁移 58）：
/// 关联随快照走；页面去重与计划启停联动由应用层负责。
/// v9：新增 Record::Plan（长程计划整行，P1 计划拆解）与 goals 行的
/// plan_id/step_index 两列；跨 v8/v9 同样整份隔离（新增 serde 变体后
/// 旧端标签分发失败会整份拒收，必须显式 bump）。
/// 同步语义：定义随人走，激活看平台——stdio 的 platform 变体不再导致
/// 整表排除；行上不含 headers（凭据不离本机）与 trusted（信任是本机
/// 事实，apply 强制置 0 回到逐次审批）。新增 serde 变体后旧端标签分发
/// 失败会整份拒收，跨 v4/v5 必须显式 bump——与 wire 枚举不同（那边
/// append-only 可被旧端忽略）。
// v10 carries dataset knowledge-language policy. Capability evidence remains
// local and is learned from authenticated origin operations after import.
// Older applications reject the snapshot rather than silently using Chinese.
// v13: memory claims/policies/decisions and completed content-addressed translations.
// v12: dedicated task discussions and immutable outcome context/idempotency.
pub(crate) const SNAPSHOT_VERSION: u32 = 13;

/// 随快照携带的表。QUERIES 必须真实覆盖这里的每一张（覆盖性由门禁测试
/// `snapshot_carries_every_table_or_explicitly_excludes_it` 兜住：新增表不登记
/// 会直接红，再也不会静默断档）。
pub(crate) const SNAPSHOT_CARRIED_TABLES: &[&str] = &[
    "events",
    "wiki_pages",
    "wiki_revisions",
    "knowledge_maintenance_reviews",
    "knowledge_reading_states",
    "conversations",
    "messages",
    "message_response_links",
    "input_records",
    "event_analyses",
    "event_recordability_decisions",
    "todos",
    "habit_nudges",
    "habit_page_links",
    "goals",
    "goal_plans",
    "rules",
    "sync_object_heads",
    "sync_known_revisions",
    "sync_members",
    "sync_message_order",
    "sync_operations",
    "sync_checkpoint_operations",
    "sync_conflicts",
    "sync_checkpoint_providers",
    "sync_provider_versions",
    "sync_wire_outbox",
    "ai_provider_configs",
    "wiki_assets",
    // 技能跨设备分发（migration 41/42）：技能文件字节随整库快照走，
    // 接收端 reconcile 用它落盘；墓碑拦「已卸载技能」被旧分发复活。
    "skill_files",
    "skill_tombstones",
    // MCP 定义（迁移 48 平台标签方案）：随快照携带，apply 不含 headers 与
    // trusted（见 Record::McpServer 文档）。
    "mcp_servers",
    // 负知识（摘录孵化闭环）：identity/opinion/reject_reason 是「记住我
    // 否定过」的最小面，快照表很小；判定 wiki_pages.opinion 本就同步。
    "knowledge_sources",
    "dataset_content_language",
    "personal_memory_claims",
    "personal_memory_document",
    "personal_memory_policy",
    "personal_memory_goal_links",
    "personal_memory_decisions",
    "translation_artifacts",
];

pub(crate) const SNAPSHOT_EXCLUDED_TABLES: &[(&str, &str)] = &[
    // Directory cursors belong to this database; page writes rebuild the local generation.
    ("wiki_directory_version", "local-wiki-directory-cursor-generation"),
    ("scout_analysis_responses", "local-scout-model-responses"),
    ("scout_evidence_requests", "local-scout-collection-attempts"),
    ("memory_sync_dirty", "local-sync-capture"),
    ("translation_sync_dirty", "local-sync-capture"),
    // 设备身份与签名私钥：快照是给新设备的，身份由接收端自己初始化。
    ("sync_local_vault", "local-identity-and-keys"),
    ("sync_replica", "local-identity-and-keys"),
    (
        "sync_language_capabilities",
        "authenticated-local-capability-evidence",
    ),
    // Provider key 材料不离本机（key 不回收披露）；配置经 provider bundle 走。
    ("provider_edit_tokens", "local-provider-secrets-and-state"),
    ("provider_key_policy", "local-provider-secrets-and-state"),
    ("provider_key_secrets", "local-provider-secrets-and-state"),
    // 命名密钥库（迁移 70）：凭据本体绝不入快照；消费方只携带
    // {{secret:name}} 占位符（公开无害引用名），新设备在本机补装值。
    ("named_secrets", "local-named-secrets"),
    ("prompt_reading_tasks", "local-prompt-task-bindings"),
    (
        "prompt_bundle_language_generations",
        "local-prompt-task-bindings",
    ),
    ("knowledge_language_artifacts", "local-language-provenance"),
    (
        "knowledge_artifact_languages",
        "embedded-artifact-language-provenance",
    ),
    ("prompt_definitions", "local-prompt-management"),
    // Wiki tag index is derived from wiki_pages.tags and rebuilt by migration triggers.
    ("wiki_tags", "derived-from-wiki-pages"),
    ("wiki_page_tags", "derived-from-wiki-pages"),
    // Synthesis nodes and context snapshots are local runtime caches, not user-authored data.
    (
        "translation_attempts",
        "local-generated-translation-responses",
    ),
    (
        "translation_parts",
        "local-generated-translation-dependencies",
    ),
    ("knowledge_synthesis_checkpoints", "local-ai-work-cache"),
    (
        "conversation_context_snapshots",
        "local-context-assembly-state",
    ),
    ("prompt_revisions", "local-prompt-management"),
    ("prompt_activations", "local-prompt-management"),
    ("prompt_language_preferences", "local-prompt-management"),
    ("prompt_bundles", "local-prompt-management"),
    ("prompt_bundle_entries", "local-prompt-management"),
    // 洞见浮现台账（迁移 71）：本机排队/频控/动作状态，对齐 habit_nudge_fires
    // 的「本机行」定位——卡片消息随 messages 同步，副设备按消息正文就重建
    // 本机台账，台账本身不进快照。
    ("digest_insight_surfacings", "local-digest-insight-ledger"),
    // Scout 情报镜像（迁移 85）：本机派生物——镜像表 + 设置（含本机水位）
    // 整体不进快照；新设备在本机自行配置拉取重建。
    ("scout_findings_mirror", "local-scout-mirror"),
    ("scout_settings", "local-scout-mirror"),
    ("scout_sync_cursor", "local-scout-mirror"),
    ("scout_analysis_jobs", "local-scout-analysis"),
    ("scout_research_drafts", "local-scout-drafts"),
    // 周报是镜像的派生统计与模型判断（迁移 100）：各设备按自己的镜像生成。
    ("scout_weekly_reports", "local-scout-weekly"),
    // 成员授权与密钥材料：经 enrollment/signed roster 渠道走，不夹带。
    ("sync_authority", "enrollment-channel"),
    ("sync_authority_versions", "enrollment-channel"),
    ("sync_member_keys", "enrollment-channel"),
    ("sync_member_state", "enrollment-channel"),
    // 发布时由 manifest.frontiers 覆盖校验重建。
    ("sync_frontiers", "rebuilt-from-manifest-at-publish"),
    // GC 只认本设备的应用层水位，不跨设备继承。
    ("sync_gc_state", "per-device-gc-watermark"),
    // 本机同步收发/传输/迁移残留状态：不属于数据集内容。
    // MCP 服务器定义随快照走（迁移 48）：stdio 命令是平台绑定事实，靠
    // platform 标签分发而非整表不同步（远程 http 行标 all 即可全端可用）。
    // 排除面由 apply 闸门兑现：不含 headers（凭据）与 trusted（信任是
    // 本机事实，落表强制置 0）。若未来要回到 per-device，必须连同
    // Record::McpServer 与门禁测试一起撤。
    // ("mcp_servers", "per-device-execution-environment"),
    ("ai_provider_sync_order", "rebuilt-by-provider-bundle-apply"),
    // 运行时 failover 落点（迁移 55）：本机会话事实，永不入同步域——
    // 入域则 bundle 明文随每次 failover 漂移（对端已 ack 信封无限 re-seal）。
    ("ai_provider_runtime_active", "per-device-runtime-failover"),
    ("analysis_jobs", "per-device-sync-state"),
    ("sync_operation_fragment_outbox", "per-device-sync-state"),
    ("sync_operation_fragment_parts", "per-device-sync-state"),
    ("sync_operation_fragments", "per-device-sync-state"),
    ("sync_operations_new", "per-device-sync-state"),
    ("sync_outbox", "per-device-sync-state"),
    ("sync_provider_dirty", "per-device-sync-state"),
    ("sync_provider_state", "per-device-sync-state"),
    ("sync_provider_versions_new", "per-device-sync-state"),
    ("sync_receipts", "per-device-sync-state"),
    ("sync_relay_cursors", "per-device-sync-state"),
    // 「必表态」审计（迁移 61）：relay 邮件 id 是本机扫描事实，对端另有自己的
    // 扫描进度；带进快照只会让接收方继承一堆与自己信箱无关的计数。
    ("sync_wire_rejections", "per-device-sync-state"),
    ("sync_snapshot_chunks", "per-device-sync-state"),
    ("sync_snapshot_export_wires", "per-device-sync-state"),
    ("sync_snapshot_exports", "per-device-sync-state"),
    ("sync_snapshot_export_chunks", "per-device-sync-state"),
    ("sync_snapshot_target", "per-device-sync-state"),
    ("sync_snapshots", "per-device-sync-state"),
    ("sync_wire_receipts", "per-device-sync-state"),
    // seq_hint 发号器（迁移 59）：纯本机计数器，同 outbox 收发行状态，
    // 不入数据集内容。
    ("sync_wire_seq", "per-device-sync-state"),
    // 应用记录时用 sync_mark_wiki_slug_seen 重建。
    ("sync_wiki_slug_seen", "derived-on-apply"),
    // 规则触发命中挂本地事件（events 不同步，提醒在哪台设备响是设备侧行为）；
    // 偏好开关同理。规则触发词字段随 rules 行携带。
    ("rule_hits", "local-event-reminders"),
    // 对话影子校验命中（迁移 54）：预筛/判定记录挂本地会话与消息，
    // messages 本身不同步，命中记录同样留在产生它的设备上（同 rule_hits）。
    ("chat_rule_hits", "local-event-reminders"),
    ("chat_action_rule_checks", "local-chat-execution-state"),
    ("chat_rule_reviews", "local-event-reminders"),
    ("chat_rule_page_evidence", "local-event-reminders"),
    // 定时提醒的本机触发去重（migration 50）：「提醒在哪台设备响是设备侧行为」，
    // 多设备各自弹各自的，不同步触发记录（与 rule_hits 同纪律）。
    ("todo_reminder_fires", "local-event-reminders"),
    // 习惯问候的触发/回答状态是本机事实（同 todo_reminder_fires）；计划本身
    // habit_nudges 随快照走。
    ("habit_nudge_fires", "local-event-reminders"),
    ("rule_trigger_settings", "local-event-reminders"),
    // 情感回访偏好与记账：本机提醒体验状态，不属于跨设备数据集。
    ("companion_settings", "local-event-reminders"),
    // guidance 采纳反馈（遗留收口切片 B）：只记不外推的本机度量，
    // analysis 随快照走但反馈不跨设备复制（与 rule_hits feedback 同纪律）。
    ("guidance_feedback", "local-event-reminders"),
    // 本机应用配置（含 web_search 凭据），不是数据集内容。
    ("app_meta", "local-app-config"),
    ("network_settings", "local-app-config"),
    ("schema_migrations", "local-app-config"),
    ("web_search_configs", "local-app-config"),
    // 聊天执行/排程本地状态。
    ("chat_input_effects", "local-chat-execution-state"),
    ("chat_input_queue", "local-chat-execution-state"),
    ("chat_page_tasks", "local-chat-execution-state"),
    ("chat_proposal_decisions", "local-chat-execution-state"),
    ("chat_queue_dispatch", "local-chat-execution-state"),
    ("chat_run_events", "local-chat-execution-state"),
    ("chat_run_requests", "local-chat-execution-state"),
    ("chat_runs", "local-chat-execution-state"),
    ("chat_summary_nodes", "local-chat-execution-state"),
    ("chat_tool_exchanges", "local-chat-execution-state"),
    ("chat_tool_checkpoints", "local-chat-execution-state"),
    ("chat_evidence_dependencies", "local-chat-execution-state"),
    ("chat_compaction_attempts", "local-chat-execution-state"),
    ("ai_provider_capabilities", "local-provider-capabilities"),
    ("ai_request_diagnostics", "local-provider-diagnostics"),
    ("ai_request_attempts", "local-provider-diagnostics"),
    (
        "context_budget_settings",
        "local-context-budget-preferences",
    ),
    // 翻篇标记引用本机摘要节点（同上域）；跨端以消息为准按需重建，
    // Node 缺失时装配退回原文——配套性检查（P4）前不同步。
    ("conversation_page_marks", "local-chat-execution-state"),
    ("pending_actions", "local-chat-execution-state"),
    ("suggestion_feedback", "local-chat-execution-state"),
    // knowledge 管线本地产物，不在同步数据集（不产生 op）。用户语义状态
    // （maintenance_reviews 评审行 / reading_states 阅读状态）已入快照
    // carried 集——双设备 issue 关闭与已读/收藏互见；其余管道过程产物
    // （jobs/runs/snapshots/metrics/topic_plans…）每设备本地重算，永久排除。
    ("knowledge_artifact_adoptions", "local-knowledge-pipeline"),
    // 周期报告与偏差检测（R3）：管道产物，本机回顾状态不跨设备复制
    // （report/stats 本地可重算，偏差与已读是本机体验状态）。
    ("deviation_reports", "local-knowledge-pipeline"),
    // 目标航向偏离检测提醒（Phase G4）：本地 worker 评估与退避交互产物，不跨设备同步。
    ("goal_compass_nudges", "local-goal-compass-nudges"),
    ("goal_compass_authority", "local-goal-compass-nudges"),
    ("goal_compass_assessments", "local-goal-compass-nudges"),
    ("goal_compass_feedback", "local-goal-compass-nudges"),
    ("knowledge_artifact_versions", "local-knowledge-pipeline"),
    ("knowledge_background_runs", "local-knowledge-pipeline"),
    ("knowledge_dependencies", "local-knowledge-pipeline"),
    ("chat_background_tasks", "local-chat-background-tasks"),
    ("knowledge_digest_jobs", "local-knowledge-pipeline"),
    ("knowledge_digest_runs", "local-knowledge-pipeline"),
    ("knowledge_generations", "local-knowledge-pipeline"),
    (
        "personal_memory_model_artifacts",
        "local-personal-memory-model-output",
    ),
    ("knowledge_metadata", "local-knowledge-pipeline"),
    // 页级 TL;DR 索引（迁移 82）：本机后台生成的派生摘要，按 content_hash
    // 锚定页面版本，换设备后台重建即可，不进快照。
    ("page_tldr", "local-knowledge-pipeline"),
    // TL;DR 回填的退避账本（迁移 83）：本机后台运行状态。
    ("page_tldr_backoff", "local-knowledge-pipeline"),
    // 知识页词法索引（迁移 84）：FTS5 虚表及其影子表、文档号映射和待重建
    // 队列。本机派生物，换设备后由页面触发器标脏、在本机重建。
    ("conversation_topics", "local-search-index"),
    ("conversation_topic_artifacts", "local-search-index"),
    ("conversation_topic_fts", "local-search-index"),
    ("conversation_topic_fts_config", "local-search-index"),
    ("conversation_topic_fts_data", "local-search-index"),
    ("conversation_topic_fts_docsize", "local-search-index"),
    ("conversation_topic_fts_idx", "local-search-index"),
    ("conversation_topic_fts_content", "local-search-index"),
    ("conversation_fts", "local-search-index"),
    ("conversation_fts_config", "local-search-index"),
    ("conversation_fts_data", "local-search-index"),
    ("conversation_fts_docsize", "local-search-index"),
    ("conversation_fts_idx", "local-search-index"),
    ("conversation_fts_content", "local-search-index"),
    ("conversation_search_dirty", "local-search-index"),
    ("conversation_search_docs", "local-search-index"),
    ("wiki_fts", "local-search-index"),
    ("wiki_fts_config", "local-search-index"),
    ("wiki_fts_data", "local-search-index"),
    ("wiki_fts_docsize", "local-search-index"),
    ("wiki_fts_idx", "local-search-index"),
    ("wiki_search_docs", "local-search-index"),
    ("wiki_search_dirty", "local-search-index"),
    ("knowledge_page_sources", "local-knowledge-pipeline"),
    ("knowledge_proposals", "local-knowledge-pipeline"),
    ("knowledge_refresh_jobs", "local-knowledge-pipeline"),
    ("knowledge_reconsolidation_jobs", "local-knowledge-pipeline"),
    ("knowledge_relations", "local-knowledge-pipeline"),
    ("knowledge_review_decisions", "local-knowledge-pipeline"),
    ("knowledge_semantic_issues", "local-knowledge-pipeline"),
    ("knowledge_snapshot_metrics", "local-knowledge-pipeline"),
    ("knowledge_snapshots", "local-knowledge-pipeline"),
    ("knowledge_source_pages", "local-knowledge-pipeline"),
    // Event readings are local derived model work, never personal source
    // events or transferable prompt/lease ownership.
    ("event_reading_authority", "local-event-reading-permissions"),
    ("event_reading_tasks", "local-event-reading-cache"),
    ("event_reading_nodes", "local-event-reading-cache"),
    ("event_reading_dependencies", "local-event-reading-cache"),
    ("event_reading_schedule", "local-event-reading-scheduler"),
    ("knowledge_source_readings", "local-knowledge-pipeline"),
    ("knowledge_topic_plan_pages", "local-knowledge-pipeline"),
    ("knowledge_topic_plans", "local-knowledge-pipeline"),
    ("knowledge_topic_replacements", "local-knowledge-pipeline"),
    ("knowledge_usage", "local-knowledge-pipeline"),
    (
        "personal_memory_extraction_state",
        "local-personal-memory-scheduler",
    ),
    (
        "conversation_history_exclusions",
        "local-personal-memory-permissions",
    ),
    ("personal_memory_receipts", "local-personal-memory-usage"),
    (
        "personal_memory_inspections",
        "local-personal-memory-restrictions",
    ),
    // 实体/洞察等本地 AI 产物，可由事件重算。
    ("daily_review_sources", "local-ai-artifacts"),
    ("daily_reviews", "local-ai-artifacts"),
    ("entity_aliases", "local-ai-artifacts"),
    ("entity_facts", "local-ai-artifacts"),
    ("entity_merge_snapshots", "local-ai-artifacts"),
    ("entity_merges", "local-ai-artifacts"),
    ("insights", "local-ai-artifacts"),
    ("relations", "local-ai-artifacts"),
    ("token_usage", "local-ai-artifacts"),
    ("wiki_log", "local-ai-artifacts"),
];

pub(crate) const CHUNK_BYTES: usize = 256 * 1024;
pub(crate) const MAX_RECORD_BYTES: usize = 20 * 1024 * 1024;
pub(crate) const MAX_SNAPSHOT_BYTES: usize = 256 * 1024 * 1024;
pub(crate) const MAX_CHUNKS: usize = MAX_SNAPSHOT_BYTES / CHUNK_BYTES + 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SnapshotChunk {
    pub(crate) id: String,
    pub(crate) index: usize,
    pub(crate) data: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SnapshotManifest {
    pub version: u32,
    pub id: String,
    pub dataset_id: String,
    pub source_device_id: String,
    pub recipient_device_id: String,
    pub processor_device_id: String,
    pub key_version: u64,
    pub chunks: usize,
    pub bytes: usize,
    pub records: usize,
    pub digest: String,
    pub frontiers: BTreeMap<String, i64>,
    pub logical_clock: i64,
    /// 传输方式。`None`/`Some("mail")` = 逐片走信件（旧路径）；`Some("blob")` =
    /// 分片在 relay 的 blob 上，只有这份 manifest 走信件当信令。由发送端签名覆盖，
    /// 接收端据此决定去哪拉，不嗅探、不猜。
    #[serde(default)]
    pub transport: Option<String>,
    /// blob 身份（`transport == "blob"` 时必填）。
    #[serde(default)]
    pub blob_id: Option<String>,
}

/// `snapshot-start:{id}` 的载荷：分片在哪个 blob 上。
///
/// 为什么需要这条信令：blob 传输是**流式**的，manifest（含片数/摘要）要到最后一
/// 片才生成，而 relay 的 blob 配额远小于整份快照。接收端若等 manifest 才知道去
/// 哪拉，发送端就会卡在「等 ack」、接收端卡在「等 manifest」，双边互等。
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SnapshotStart {
    pub(crate) version: u32,
    pub(crate) blob_id: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MessageOrder {
    pub(crate) origin_stream_id: String,
    pub(crate) origin_sequence: i64,
    pub(crate) logical_clock: i64,
    pub(crate) input_message_id: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Record {
    PersonalMemory {
        id: String,
        document: String,
    },
    Translation {
        artifact: crate::storage::sync::reading_artifacts::TranslationRecord,
    },
    KnowledgeLanguage {
        value: crate::language::policy::KnowledgeLanguagePolicy,
    },
    Event {
        value: EventRecord,
        status: String,
        processed_at: Option<String>,
        updated_at: String,
    },
    Conversation {
        value: ConversationRecord,
    },
    Message {
        value: MessageRecord,
        order: Option<MessageOrder>,
    },
    Input {
        value: InputRecord,
    },
    Analysis {
        id: String,
        event_id: String,
        prompt_version: String,
        result_json: String,
        created_at: String,
        #[serde(default)]
        language: Option<crate::language::policy::ArtifactLanguage>,
    },
    Classification {
        id: String,
        event_id: String,
        recordable: bool,
        event_kind: String,
        reason: String,
        created_at: String,
    },
    KnowledgeReview {
        fingerprint: String,
        page_id: String,
        resolution: String,
        created_at: String,
        issue_description: Option<String>,
    },
    KnowledgeReadingState {
        page_id: String,
        state: String,
        updated_at: String,
    },
    Head {
        object_kind: String,
        object_id: String,
        revision_id: String,
        deleted: bool,
    },
    KnownRevision {
        object_kind: String,
        object_id: String,
        revision_id: String,
    },
    Member {
        device_id: String,
        stream_id: String,
        active: bool,
        source_proof: Option<String>,
    },
    Checkpoint {
        op_id: String,
        origin_device_id: String,
        origin_stream_id: String,
        origin_sequence: i64,
        payload_hash: String,
    },
    Operation {
        value: SyncOperation,
        state: String,
        payload_hash: String,
    },
    Conflict {
        op_id: String,
        object_kind: String,
        object_id: String,
        current_revision: Option<String>,
        reason: String,
    },
    ProviderCheckpoint {
        revision_id: String,
        content_hash: String,
    },
    Provider {
        value: ProviderBundle,
    },
    WikiPage {
        id: String,
        slug: String,
        page_kind: String,
        title: String,
        summary: String,
        content_md: String,
        tags: String,
        source_event_ids: String,
        evidence_count: i64,
        first_seen_at: String,
        last_seen_at: String,
        status: String,
        created_at: String,
        updated_at: String,
        source_url: Option<String>,
        area: Option<String>,
        based_on: Option<String>,
        content_type: Option<String>,
        human_edited_at: Option<String>,
        opinion: Option<String>,
        knowledge_epoch: i64,
    },
    WikiRevision {
        id: String,
        page_id: String,
        content_md: String,
        reason: String,
        source_event_id: Option<String>,
        created_at: String,
        #[serde(default)]
        language: Option<crate::language::policy::ArtifactLanguage>,
    },
    Todo {
        id: String,
        title: String,
        status: String,
        priority: String,
        due_at: Option<String>,
        /// SQLite json_object 对本列输出 0/1 整数（不是 true/false），镜像类型用 i64。
        reminder: i64,
        related_event_id: Option<String>,
        related_wiki_slug: Option<String>,
        discussion_page_id: Option<String>,
        note: Option<String>,
        created_at: String,
        updated_at: String,
    },
    HabitNudge {
        value: HabitNudgeRecord,
    },
    /// 习惯页与问候计划的关联（迁移 58）：页面 → 计划多对一，去重靠
    /// page_slug 唯一索引；启停联动在应用层，不在快照 apply 里做。
    HabitPageLink {
        id: String,
        page_slug: String,
        nudge_id: String,
        status: String,
        source: String,
        created_at: String,
        updated_at: String,
    },
    Goal {
        id: String,
        content: String,
        phase: String,
        status: String,
        #[serde(default)]
        why: Option<String>,
        #[serde(default)]
        current_focus: Option<String>,
        #[serde(default)]
        blocker: Option<String>,
        #[serde(default)]
        done_criteria: Option<String>,
        #[serde(default)]
        plan_id: Option<String>,
        #[serde(default)]
        step_index: Option<i64>,
        created_at: String,
        updated_at: String,
        superseded_at: Option<String>,
    },
    /// 长程计划整行（P1，AI 为中心的意图拆解）：goals.plan_id/step_index
    /// 把步骤目标挂到计划上；assumptions 是 JSON 数组文本。
    Plan {
        id: String,
        intent_text: String,
        #[serde(default)]
        vision: String,
        #[serde(default)]
        assumptions: String,
        status: String,
        created_at: String,
        updated_at: String,
    },
    Rule {
        #[serde(default)]
        always_check: bool,
        trigger_scene: Option<String>,
        trigger_keywords: Option<String>,
        id: String,
        content: String,
        status: String,
        created_at: String,
        updated_at: String,
        conversation_id: Option<String>,
        review_version: i64,
        /// 语义内核（迁移 56 新增；旧快照行可能缺失）
        #[serde(default)]
        essence: Option<String>,
    },
    /// 台账行（文件名片，字节不落库，§31b）：随 QUERIES 常规携带。
    WikiAsset {
        /// 相对数据目录的确定性路径（tweet_images/<tweet_id>/img_N.ext）。
        rel: String,
        sha256: String,
        mime: String,
        size: i64,
    },
    /// 文件字节段（导出器从发送端磁盘读出，接收端直接落盘）。
    WikiFile {
        rel: String,
        sha256: String,
        mime: String,
        size: i64,
        /// 字节的 hex 编码（2×size）；apply 端解码并复核长度与哈希。
        bytes_hex: String,
    },
    /// 技能分发（migration 41）：技能目录内单文件字节，skill_id×rel 主键。
    SkillFile {
        skill_id: String,
        rel: String,
        sha256: String,
        size: i64,
        updated_at: String,
        /// 字节的 hex 编码（2×size）；apply 端解码并复核长度与哈希。
        bytes_hex: String,
    },
    /// 技能墓碑（migration 41）：拦截已卸载技能被旧分发复活。
    SkillTombstone {
        skill_id: String,
        updated_at: String,
    },
    /// MCP 服务器定义（迁移 48 平台标签方案）：定义随人走，激活看平台。
    /// 不含 headers_json，env_json 仅保留空兼容字段（凭据不入快照）与
    /// trusted（信任是本机事实，apply 强制置 0）。platform 值域
    /// all/linux/macos/windows；接收端 (name,platform) 已有行则本机获胜
    /// （INSERT OR IGNORE 对 id 与 (name,platform) 两个唯一目标都静默跳过）。
    McpServer {
        id: String,
        name: String,
        /// 旧快照缺省为空；新字段不改变记录标签与快照版本。
        #[serde(default)]
        keywords: String,
        platform: String,
        transport: String,
        command: String,
        args_json: String,
        env_json: String,
        url: String,
        enabled: bool,
        created_at: String,
        updated_at: String,
    },
    /// 负知识台账（摘录孵化闭环，migration 50）：identity 同源识别 +
    /// 否定原因。kind/locator 仅作展示面；接收端 upsert 保守（已有行不
    /// 覆盖 opinion——台账是导入事实，本机导入时间线更可信）。
    KnowledgeSource {
        id: String,
        identity: String,
        /// tag 与字段同名冲突，沿用 WikiPage 变体的 page_kind 先例
        source_kind: String,
        locator: Option<String>,
        opinion: Option<String>,
        reject_reason: Option<String>,
        created_at: String,
    },
}

// rowid is only a cursor inside this one pinned source view, never a replicated
// identity or display-order key. Parent messages exist before their children in
// supported write paths; the importer refuses forward/cyclic parent references.
pub(crate) const QUERIES: &[&str] = &[
    "SELECT rowid,json_object('kind','knowledge_language','value',json_object('output_locale',output_locale,'policy_version',policy_version,'generation',generation,'authority_revision',authority_revision,'changed_by',changed_by,'updated_at',updated_at,'dataset_id',dataset_id,'owner_signature',owner_signature)) FROM dataset_content_language WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','event','value',json_object('id',id,'occurred_at',occurred_at,'recorded_at',recorded_at,'raw_text',raw_text,'source',source,'created_at',created_at),'status',status,'processed_at',processed_at,'updated_at',updated_at) FROM events WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','wiki_page','id',id,'slug',slug,'page_kind',kind,'title',title,'summary',summary,'content_md',content_md,'tags',tags,'source_event_ids',source_event_ids,'evidence_count',evidence_count,'first_seen_at',first_seen_at,'last_seen_at',last_seen_at,'status',status,'created_at',created_at,'updated_at',updated_at,'source_url',source_url,'area',area,'based_on',based_on,'content_type',content_type,'human_edited_at',human_edited_at,'opinion',opinion,'knowledge_epoch',knowledge_epoch) FROM wiki_pages WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','wiki_revision','id',id,'page_id',page_id,'content_md',content_md,'reason',reason,'source_event_id',source_event_id,'created_at',created_at,'language',json((SELECT metadata_json FROM knowledge_artifact_languages WHERE artifact_kind='wiki_revision' AND artifact_id=wiki_revisions.id))) FROM wiki_revisions WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','knowledge_review','fingerprint',fingerprint,'page_id',page_id,'resolution',resolution,'created_at',created_at,'issue_description',issue_description) FROM knowledge_maintenance_reviews WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','knowledge_reading_state','page_id',page_id,'state',state,'updated_at',updated_at) FROM knowledge_reading_states WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','wiki_asset','rel',rel,'sha256',sha256,'mime',mime,'size',size) FROM wiki_assets WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','conversation','value',json_object('id',id,'title',title,'tag',tag,'archived',json(CASE WHEN archived=1 THEN 'true' ELSE 'false' END),'wiki_page_slug',wiki_page_slug,'goal_id',goal_id,'assistant_mode',assistant_mode,'created_at',created_at,'updated_at',updated_at)) FROM conversations WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT m.rowid,json_object('kind','message','value',json_object('id',m.id,'conversation_id',m.conversation_id,'parent_message_id',m.parent_message_id,'role',m.role,'content',m.content,'created_at',m.created_at,'kind',m.kind,'ref',m.ref,'input_message_id',(SELECT input_message_id FROM message_response_links WHERE message_id=m.id)),'order',CASE WHEN s.message_id IS NULL THEN NULL ELSE json_object('origin_stream_id',s.origin_stream_id,'origin_sequence',s.origin_sequence,'logical_clock',s.logical_clock,'input_message_id',s.input_message_id) END) FROM messages m JOIN conversations c ON c.id=m.conversation_id LEFT JOIN sync_message_order s ON s.message_id=m.id WHERE m.rowid>?1 AND m.kind<>'scout_brief' ORDER BY m.rowid LIMIT 1",
    "SELECT i.rowid,json_object('kind','input','value',json_object('id',i.id,'raw_text',i.raw_text,'source',i.source,'event_id',i.event_id,'message_id',i.message_id,'idempotency_key',i.idempotency_key,'todo_id',i.todo_id,'todo_context',i.todo_context,'created_at',i.created_at)) FROM input_records i WHERE i.rowid>?1 AND i.event_id IS NOT NULL AND (i.message_id IS NULL OR EXISTS(SELECT 1 FROM messages m WHERE m.id=i.message_id)) ORDER BY i.rowid LIMIT 1",
    "SELECT rowid,json_object('kind','analysis','id',id,'event_id',event_id,'prompt_version',prompt_version,'result_json',result_json,'created_at',created_at,'language',json((SELECT metadata_json FROM knowledge_artifact_languages WHERE artifact_kind='analysis' AND artifact_id=event_analyses.id))) FROM event_analyses WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','classification','id',id,'event_id',event_id,'recordable',json(CASE WHEN recordable=1 THEN 'true' ELSE 'false' END),'event_kind',kind,'reason',reason,'created_at',created_at) FROM event_recordability_decisions WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','todo','id',id,'title',title,'status',status,'priority',priority,'due_at',due_at,'reminder',(reminder!=0),'related_event_id',related_event_id,'related_wiki_slug',related_wiki_slug,'discussion_page_id',discussion_page_id,'note',note,'created_at',created_at,'updated_at',updated_at) FROM todos WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','habit_nudge','value',json_object('id',id,'page_slug',page_slug,'question',question,'done_label',done_label,'done_text',done_text,'missed_label',missed_label,'missed_text',missed_text,'weekdays',weekdays,'local_time',local_time,'enabled',json(CASE WHEN enabled=1 THEN 'true' ELSE 'false' END),'created_at',created_at,'updated_at',updated_at)) FROM habit_nudges WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','habit_page_link','id',id,'page_slug',page_slug,'nudge_id',nudge_id,'status',status,'source',source,'created_at',created_at,'updated_at',updated_at) FROM habit_page_links WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','goal','id',id,'content',content,'phase',phase,'status',status,'why',why,'current_focus',current_focus,'blocker',blocker,'done_criteria',done_criteria,'created_at',created_at,'updated_at',updated_at,'superseded_at',superseded_at,'plan_id',plan_id,'step_index',step_index) FROM goals WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','plan','id',id,'intent_text',intent_text,'vision',vision,'assumptions',assumptions,'status',status,'created_at',created_at,'updated_at',updated_at) FROM goal_plans WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','rule','always_check',json(CASE check_scope WHEN 'always' THEN 'true' ELSE 'false' END),'trigger_scene',trigger_scene,'trigger_keywords',trigger_keywords,'id',id,'content',content,'status',status,'created_at',created_at,'updated_at',updated_at,'conversation_id',conversation_id,'review_version',review_version,'essence',essence) FROM rules WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT c.rowid,json_object('kind','personal_memory','id','claim:'||c.id,'document',(''||CAST(json_object('claim',json(json_object('id',c.id,'page_slug',c.page_slug,'body_hash',c.body_hash,'kind',c.kind,'subject',c.subject,'predicate',c.predicate,'state',c.state,'scope',c.scope,'conversation_id',c.conversation_id,'version',c.version,'confirmed_hash',c.confirmed_hash,'support',c.support,'valid_from',c.valid_from,'valid_until',c.valid_until,'superseded_by',c.superseded_by,'basis_json',c.basis_json,'updated_at',c.updated_at,'review_after',c.review_after,'pinned',c.pinned,'excluded',c.excluded,'salience',c.salience,'content',c.content,'validity_proposal_json',c.validity_proposal_json,'validity_goal_id',c.validity_goal_id)),'links',json((SELECT json_group_array(json_object('claim_id',claim_id,'goal_id',goal_id,'reason',reason,'created_at',created_at)) FROM personal_memory_goal_links WHERE claim_id=c.id)),'decisions',json((SELECT json_group_array(json_object('id',id,'claim_id',claim_id,'conversation_id',conversation_id,'operation',operation,'expected_version',expected_version,'args_json',args_json,'created_at',created_at)) FROM personal_memory_decisions WHERE claim_id=c.id))) AS TEXT))) FROM personal_memory_claims c WHERE c.rowid>?1 ORDER BY c.rowid LIMIT 1",
    "SELECT rowid,json_object('kind','personal_memory','id','policy:'||key,'document',(''||CAST(json_object('key',key,'value',value) AS TEXT))) FROM personal_memory_policy WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','personal_memory','id','document:personal','document',document) FROM personal_memory_document WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','translation','artifact',json_object('id',id,'source_text',source_text,'target_locale',target_locale,'contract_version',contract_version,'translated_text',translated_text,'created_at',created_at,'glossary_json',glossary_json)) FROM translation_artifacts WHERE translated_text IS NOT NULL AND rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT h.rowid,json_object('kind','head','object_kind',h.object_kind,'object_id',h.object_id,'revision_id',h.revision_id,'deleted',json(CASE WHEN h.deleted=1 THEN 'true' ELSE 'false' END)) FROM sync_object_heads h WHERE h.rowid>?1 ORDER BY h.rowid LIMIT 1",
    "SELECT r.rowid,json_object('kind','known_revision','object_kind',r.object_kind,'object_id',r.object_id,'revision_id',r.revision_id) FROM sync_known_revisions r JOIN sync_object_heads h ON h.object_kind=r.object_kind AND h.object_id=r.object_id WHERE r.rowid>?1 ORDER BY r.rowid LIMIT 1",
    "SELECT rowid,json_object('kind','member','device_id',device_id,'stream_id',stream_id,'active',json(CASE WHEN active=1 THEN 'true' ELSE 'false' END),'source_proof',(SELECT CAST(k.source_proof AS TEXT) FROM sync_member_keys k WHERE k.device_id=sync_members.device_id)) FROM sync_members WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','checkpoint','op_id',op_id,'origin_device_id',origin_device_id,'origin_stream_id',origin_stream_id,'origin_sequence',origin_sequence,'payload_hash',payload_hash) FROM sync_operations WHERE rowid>?1 AND state='applied' ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','checkpoint','op_id',op_id,'origin_device_id',origin_device_id,'origin_stream_id',origin_stream_id,'origin_sequence',origin_sequence,'payload_hash',payload_hash) FROM sync_checkpoint_operations WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','operation','value',json(payload),'state',state,'payload_hash',payload_hash) FROM sync_operations WHERE rowid>?1 AND state='conflict' ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','conflict','op_id',op_id,'object_kind',object_kind,'object_id',object_id,'current_revision',current_revision,'reason',reason) FROM sync_conflicts WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','provider_checkpoint','revision_id',revision_id,'content_hash',content_hash) FROM sync_checkpoint_providers WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','provider_checkpoint','revision_id',revision_id,'content_hash',content_hash) FROM sync_provider_versions WHERE rowid>?1 AND state='applied' ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','provider_checkpoint','revision_id',substr(message_id,10),'content_hash',payload_hash) FROM sync_wire_outbox WHERE rowid>?1 AND message_id LIKE 'provider:%' ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','skill_file','skill_id',skill_id,'rel',rel,'sha256',sha256,'size',size,'updated_at',updated_at,'bytes_hex',hex(bytes)) FROM skill_files WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    "SELECT rowid,json_object('kind','skill_tombstone','skill_id',skill_id,'updated_at',updated_at) FROM skill_tombstones WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    // MCP 定义（迁移 48）：headers_json 不导出（凭据不离本机）；trusted
    // 同理不入快照——apply 时强制置 0。
    "SELECT rowid,json_object('kind','mcp_server','id',id,'name',name,'keywords',keywords,'platform',platform,'transport',transport,'command',command,'args_json',args_json,'env_json','{}','url',url,'enabled',json(CASE WHEN enabled=1 THEN 'true' ELSE 'false' END),'created_at',created_at,'updated_at',updated_at) FROM mcp_servers WHERE rowid>?1 ORDER BY rowid LIMIT 1",
    // 负知识（摘录孵化闭环）：reject_reason 跨设备（接收端提示「你否定过
    // 这条来源」）；opinion 与 wiki_pages 双写外的台账面。
    "SELECT rowid,json_object('kind','knowledge_source','id',id,'identity',identity,'source_kind',kind,'locator',locator,'opinion',opinion,'reject_reason',reject_reason,'created_at',created_at) FROM knowledge_sources WHERE rowid>?1 ORDER BY rowid LIMIT 1",
];

pub(crate) struct SnapshotExporter {
    pub(crate) view: Store,
    pub(crate) manifest: SnapshotManifest,
    pub(crate) table: usize,
    pub(crate) cursor: i64,
    pub(crate) frame: Vec<u8>,
    pub(crate) frame_offset: usize,
    pub(crate) hash: DigestContext,
    pub(crate) finished: bool,
    /// 目录段：台账 rel 的待发队列（进入目录段时惰性构建）。
    pub(crate) files: std::vec::IntoIter<String>,
    pub(crate) data_dir: Option<std::path::PathBuf>,
}
