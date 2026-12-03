//! 周报测试：分桶确定性、判断校验、时间门禁与落库隔离。全部走临时库。

use super::*;
use crate::ai::{
    memory::ContextMessage,
    provider::{AiProvider, AiReply},
    tool::ToolSpec,
};
use crate::scout::{ScoutFinding, ScoutSettings};
use std::sync::atomic::{AtomicUsize, Ordering};

fn store() -> Store {
    let store = Store::open(
        &std::env::temp_dir().join(format!("scout-weekly-{}.db", uuid::Uuid::new_v4())),
    )
    .unwrap();
    store.register_prompts().unwrap();
    store
}

/// 2026-11-23 是周一；最近完整周 = 11-16（周一）至 11-22（周日）。
fn monday_noon() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 11, 23, 12, 0, 0).unwrap()
}

fn utc(day: u32, hour: u32) -> String {
    Local
        .with_ymd_and_hms(2026, 11, day, hour, 0, 0)
        .unwrap()
        .with_timezone(&Utc)
        .to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn configure(store: &Store, polled_at: Option<String>) {
    store
        .save_scout_settings(&ScoutSettings {
            base_url: "https://scout.example.dev".into(),
            token_secret: None,
            poll_interval_minutes: 15,
            enabled: true,
            last_polled_at: polled_at,
        })
        .unwrap();
    store
        .connection
        .execute(
            "INSERT INTO scout_sync_cursor(id,instance_id,after_id) VALUES(1,'inst',0)
             ON CONFLICT(id) DO UPDATE SET upper_id=NULL",
            [],
        )
        .unwrap();
}

fn finding(
    id: i64,
    source: &str,
    kind: &str,
    key: &str,
    at: String,
    payload: Value,
    delta: Option<Value>,
) -> ScoutFinding {
    ScoutFinding {
        id,
        source_id: source.into(),
        snapshot_id: id,
        kind: kind.into(),
        item_key: key.into(),
        payload_json: payload.to_string(),
        delta_json: delta.map(|d| d.to_string()),
        detected_at: at,
    }
}

/// 本周：agents 赛道三条（两条新进、一条涨星 +340），另有一条孤立语言桶；
/// 上周：agents 一条。镜像最早记录早于上周起点，上周可比。
fn seed(store: &Store) {
    let repo = |name: &str, topics: Value| json!({"full_name": name, "topics": topics, "language": "Python"});
    store
        .upsert_findings(&[
            finding(
                1,
                "github-newcomers",
                "new",
                "1",
                utc(2, 9),
                repo("old/seed", json!(["cli"])),
                None,
            ),
            finding(
                2,
                "github-newcomers",
                "new",
                "2",
                utc(10, 9),
                repo("a/agent-old", json!(["agents"])),
                None,
            ),
            finding(
                10,
                "github-newcomers",
                "new",
                "10",
                utc(17, 9),
                repo("a/agent-one", json!(["agents", "llm"])),
                None,
            ),
            finding(
                11,
                "github-newcomers",
                "new",
                "11",
                utc(18, 9),
                repo("b/agent-two", json!(["Agents"])),
                None,
            ),
            finding(
                12,
                "github-newcomers",
                "changed",
                "2",
                utc(19, 9),
                repo("a/agent-old", json!(["agents"])),
                Some(json!({"stargazers_count": {"from": 100, "to": 440, "diff": 340}})),
            ),
            finding(
                13,
                "github-newcomers",
                "new",
                "13",
                utc(20, 9),
                json!({"full_name": "c/solo", "language": "Zig"}),
                None,
            ),
            finding(
                14,
                "cws-discover",
                "new",
                "x",
                utc(20, 9),
                json!({"name": "Tab tool"}),
                None,
            ),
        ])
        .unwrap();
}

struct Fake {
    reply: String,
    calls: AtomicUsize,
}
impl AiProvider for Fake {
    fn generate_reply_with_tools(
        &self,
        messages: Vec<ContextMessage>,
        tools: Option<&[ToolSpec]>,
    ) -> Result<AiReply> {
        ensure!(tools.is_none(), "tools forbidden");
        ensure!(messages.len() == 2, "system + data only");
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(AiReply::text(&self.reply))
    }
}
fn fake(reply: Value) -> Fake {
    Fake {
        reply: reply.to_string(),
        calls: AtomicUsize::new(0),
    }
}

#[test]
fn buckets_use_collected_fields_and_leave_the_rest_unbucketed() {
    let keys = |source: &str, payload: Value| -> Vec<String> {
        bucket_keys(source, &payload)
            .into_iter()
            .map(|b| b.0)
            .collect()
    };
    assert_eq!(
        keys(
            "github-newcomers",
            json!({"topics": ["LLM", "llm", "agents"], "language": "Rust"})
        ),
        ["github:agents", "github:llm"]
    );
    assert_eq!(
        keys("github-newcomers", json!({"language": "Rust"})),
        ["github:lang:rust"]
    );
    assert_eq!(
        keys(
            "appstore-us-top-free",
            json!({"primaryGenreName": "Finance"})
        ),
        ["appstore:finance"]
    );
    assert_eq!(
        keys("gumroad-design", json!({"name": "Kit"})),
        ["gumroad:design"]
    );
    assert_eq!(
        keys(
            "producthunt-daily",
            json!({"title": "Notion AI for your Team 2026"})
        ),
        ["producthunt:ai", "producthunt:notion", "producthunt:team"]
    );
    assert!(keys("cws-discover", json!({"name": "Tab tool"})).is_empty());
    assert!(keys("github-newcomers", json!({})).is_empty());
}

#[test]
fn report_waits_for_a_complete_week_and_a_sync_after_it() {
    let store = store();
    seed(&store);
    // 周日还没过完时，「最近完整周」仍是上一周；周一 08:00 之前不出报告。
    let sunday_night = Local.with_ymd_and_hms(2026, 11, 22, 23, 0, 0).unwrap();
    assert_eq!(due_week(sunday_night).unwrap().0.to_string(), "2026-11-15");
    assert_eq!(due_week(monday_noon()).unwrap().0.to_string(), "2026-11-22");
    configure(&store, Some(utc(23, 12)));
    let monday_early = Local.with_ymd_and_hms(2026, 11, 23, 7, 0, 0).unwrap();
    assert!(due_week(monday_early).is_none());
    assert!(!ensure_report(&store, monday_early).unwrap());
    // 镜像上次同步在周内：窗口尾部可能缺数据。
    configure(&store, Some(utc(22, 20)));
    assert!(!ensure_report(&store, monday_noon()).unwrap());
    // 分页续传未完成。
    configure(&store, Some(utc(23, 9)));
    store
        .connection
        .execute("UPDATE scout_sync_cursor SET upper_id=99", [])
        .unwrap();
    assert!(!ensure_report(&store, monday_noon()).unwrap());
    configure(&store, Some(utc(23, 9)));
    assert!(ensure_report(&store, monday_noon()).unwrap());
    assert!(
        !ensure_report(&store, monday_noon()).unwrap(),
        "同一周只建一行"
    );
    assert_eq!(reports(&store).unwrap()[0]["week_end"], "2026-11-22");
}

#[test]
fn statistics_are_deterministic_and_trace_back_to_findings() {
    let store = store();
    seed(&store);
    configure(&store, Some(utc(23, 9)));
    assert!(ensure_report(&store, monday_noon()).unwrap());
    let report = reports(&store).unwrap()[0].clone();
    assert_eq!(report["status"], "pending");
    let stats = &report["stats"];
    assert_eq!(stats["previous_comparable"], true);
    assert_eq!(stats["totals"], json!({"findings": 5, "bucketed": 4}));
    // 只有一条的桶（llm、lang:zig）不成赛道。
    let buckets = stats["buckets"].as_array().unwrap();
    assert_eq!(buckets.len(), 1);
    let agents = &buckets[0];
    assert_eq!(agents["key"], "github:agents");
    assert_eq!(
        agents["current"],
        json!({"items": 3, "new": 2, "changed": 1, "gone": 0})
    );
    assert_eq!(
        agents["previous"],
        json!({"items": 1, "new": 1, "changed": 0, "gone": 0})
    );
    assert_eq!(agents["metrics"]["stargazers_count"], 340.0);
    assert_eq!(
        agents["evidence"][0],
        json!({"id": 12, "kind": "changed", "title": "a/agent-old",
        "source_id": "github-newcomers", "metrics": {"stargazers_count": 340.0}})
    );
}

#[test]
fn verdicts_must_cite_their_bucket_and_cannot_introduce_numbers() {
    let stats = json!({"previous_comparable": true, "buckets": [
        {"key": "github:agents", "current": {"items": 3}, "metrics": {"stargazers_count": 340.0},
         "evidence": [{"id": 12, "title": "a/agent-old"}, {"id": 10, "title": "a/agent-one"}]},
        {"key": "appstore:finance", "current": {"items": 2}, "evidence": [{"id": 30, "title": "Bank"}]},
    ]});
    let good = json!({"bucket": "github:agents", "verdict": "heating", "reason": "3 个项目有变化，累计 +340 star", "evidence": [12, 10]});
    let result = accept(&json!({"coverage": "只覆盖监控范围", "verdicts": [
        good,
        {"bucket": "github:agents", "verdict": "cooling", "reason": "重复的桶", "evidence": [12]},
        {"bucket": "appstore:finance", "verdict": "heating", "reason": "引用了别的桶", "evidence": [12]},
        {"bucket": "appstore:finance", "verdict": "cooling", "reason": "没有引用", "evidence": []},
        {"bucket": "appstore:finance", "verdict": "heating", "reason": "下载量增长 5000", "evidence": [30]},
        {"bucket": "made-up", "verdict": "flat", "reason": "不存在的桶", "evidence": []},
    ]}), &stats, 2).unwrap();
    assert_eq!(result["verdicts"], json!([good]));
    assert_eq!(result["rejected"], 5);

    // 上周不可比时只接受「无明显变化」。
    let mut incomparable = stats.clone();
    incomparable["previous_comparable"] = json!(false);
    let result = accept(&json!({"coverage": "上周数据不完整", "verdicts": [
        good,
        {"bucket": "appstore:finance", "verdict": "flat", "reason": "数据不足以比较", "evidence": []},
    ]}), &incomparable, 2).unwrap();
    assert_eq!(result["verdicts"].as_array().unwrap().len(), 1);
    assert_eq!(result["verdicts"][0]["verdict"], "flat");

    // 只把前 1 个桶交给了模型时，第 2 个桶的判断不被接受。
    let result = accept(
        &json!({"coverage": "x", "verdicts": [
            {"bucket": "appstore:finance", "verdict": "flat", "reason": "未送审", "evidence": []},
        ]}),
        &stats,
        1,
    )
    .unwrap();
    assert_eq!(result["verdicts"], json!([]));
    assert!(
        accept(&json!({"verdicts": []}), &stats, 2).is_err(),
        "缺少覆盖说明"
    );
    assert!(accept(&json!({"coverage": "x"}), &stats, 2).is_err());
}

#[test]
fn judgement_runs_once_and_keeps_statistics_when_the_model_fails() {
    let store = store();
    seed(&store);
    configure(&store, Some(utc(23, 9)));
    assert!(ensure_report(&store, monday_noon()).unwrap());
    let prompt = store
        .resolve_prompt(PROMPT_KEY, "zh-Hans")
        .unwrap()
        .revision
        .body;

    // 非 JSON 回包：记失败并退避，统计仍可读，退避期内不重复请求。
    let broken = Fake {
        reply: "抱歉，我无法判断".into(),
        calls: AtomicUsize::new(0),
    };
    assert!(judge(&store, &broken, &prompt, "zh-Hans").unwrap());
    assert!(!judge(&store, &broken, &prompt, "zh-Hans").unwrap());
    assert_eq!(broken.calls.load(Ordering::SeqCst), 1);
    let report = reports(&store).unwrap()[0].clone();
    assert_eq!(report["status"], "pending");
    assert_eq!(report["stats"]["buckets"][0]["key"], "github:agents");

    store
        .connection
        .execute("UPDATE scout_weekly_reports SET retry_after=0", [])
        .unwrap();
    let good = fake(json!({"coverage": "只覆盖 GitHub 新项目榜", "verdicts": [
        {"bucket": "github:agents", "verdict": "heating", "reason": "本周 3 个项目有变化，上周 1 个", "evidence": [12]},
        {"bucket": "github:agents", "verdict": "flat", "reason": "重复", "evidence": []},
    ]}));
    assert!(judge(&store, &good, &prompt, "zh-Hans").unwrap());
    assert!(
        !judge(&store, &good, &prompt, "zh-Hans").unwrap(),
        "已判断的报告不再请求"
    );
    assert_eq!(good.calls.load(Ordering::SeqCst), 1);
    let report = reports(&store).unwrap()[0].clone();
    assert_eq!(report["status"], "judged");
    assert_eq!(report["judgement"]["verdicts"][0]["verdict"], "heating");
    assert_eq!(report["judgement"]["rejected"], 1);
}

#[test]
fn late_results_and_exhausted_attempts_do_not_write_verdicts() {
    let store = store();
    seed(&store);
    configure(&store, Some(utc(23, 9)));
    assert!(ensure_report(&store, monday_noon()).unwrap());
    let prompt = store
        .resolve_prompt(PROMPT_KEY, "zh-Hans")
        .unwrap()
        .revision
        .body;

    // 请求期间租约被别的执行者接手：迟到结果不落库。
    struct Stolen<'a>(&'a Store);
    impl AiProvider for Stolen<'_> {
        fn generate_reply_with_tools(
            &self,
            _: Vec<ContextMessage>,
            _: Option<&[ToolSpec]>,
        ) -> Result<AiReply> {
            self.0
                .connection
                .execute("UPDATE scout_weekly_reports SET owner='other'", [])?;
            Ok(AiReply::text(
                r#"{"coverage":"x","verdicts":[{"bucket":"github:agents","verdict":"flat","reason":"迟到","evidence":[]}]}"#,
            ))
        }
    }
    assert!(judge(&store, &Stolen(&store), &prompt, "zh-Hans").unwrap());
    assert_eq!(reports(&store).unwrap()[0]["judgement"], Value::Null);

    store
        .connection
        .execute(
            "UPDATE scout_weekly_reports SET attempts=3,lease_until=0",
            [],
        )
        .unwrap();
    let unused = fake(json!({"coverage": "x", "verdicts": []}));
    assert!(!judge(&store, &unused, &prompt, "zh-Hans").unwrap());
    assert_eq!(unused.calls.load(Ordering::SeqCst), 0);
    assert_eq!(reports(&store).unwrap()[0]["status"], "unavailable");
}

#[test]
fn a_week_without_tracks_is_closed_without_calling_the_model() {
    let store = store();
    store
        .upsert_findings(&[finding(
            1,
            "cws-discover",
            "new",
            "x",
            utc(18, 9),
            json!({"name": "Tab tool"}),
            None,
        )])
        .unwrap();
    configure(&store, Some(utc(23, 9)));
    assert!(ensure_report(&store, monday_noon()).unwrap());
    let report = reports(&store).unwrap()[0].clone();
    assert_eq!(report["status"], "judged");
    assert_eq!(report["stats"]["previous_comparable"], false);
    assert_eq!(
        report["stats"]["totals"],
        json!({"findings": 1, "bucketed": 0})
    );
    assert!(pending(&store).unwrap().is_none());
}
