//! 周报综合层（方向稿 2026-11-17 §3）：对本机 findings 镜像做确定性分桶，
//! 再由模型只归纳、不发明地给出升温／降温／无变化判断。
//!
//! - 统计与判断分两步落库：统计不依赖模型，模型失败或未配置时统计照常可读；
//! - 判断逐条校验：分桶 key、引用的条目 id、理由里的数字都必须来自该分桶的
//!   输入，校验不过的判断丢弃并计数，不写入；
//! - 只处理最近一个完整周，且要求镜像在该周结束后同步过，不用不完整的数据
//!   下结论。上周数据不可比时不接受升温／降温。

use crate::storage::Store;
use anyhow::{Result, ensure};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, SecondsFormat, TimeZone, Utc};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const ALGORITHM: &str = "bucket-v1";
const PROMPT_KEY: &str = "scout.weekly_contract";
const MAX_BUCKETS: usize = 10;
const MAX_EVIDENCE: usize = 6;
const MAX_FINDINGS: i64 = 20_000;
const COUNTERS: [&str; 4] = [
    "stargazers_count",
    "forks_count",
    "rating_count",
    "ratings_count",
];
/// Product Hunt 只有标题可分桶；这些词不构成赛道。
const STOPWORDS: [&str; 24] = [
    "the", "and", "for", "with", "your", "you", "from", "that", "this", "all", "one", "new", "app",
    "pro", "get", "any", "now", "our", "out", "how", "use", "its", "are", "can",
];

struct Finding {
    id: i64,
    source_id: String,
    kind: String,
    item_key: String,
    payload: Value,
    delta: Value,
}

/// 一条 finding 落进哪些桶：(key, 展示名, 平台)。没有可分桶字段返回空。
fn bucket_keys(source_id: &str, payload: &Value) -> Vec<(String, String, &'static str)> {
    let text = |key: &str| {
        payload[key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    if source_id.starts_with("github") {
        let topics: Vec<_> = payload["topics"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|t| t.trim().to_lowercase())
            .filter(|t| !t.is_empty())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|t| (format!("github:{t}"), t, "github"))
            .collect();
        if !topics.is_empty() {
            return topics;
        }
        return text("language")
            .map(|l| {
                (
                    format!("github:lang:{}", l.to_lowercase()),
                    l.to_owned(),
                    "github",
                )
            })
            .into_iter()
            .collect();
    }
    if source_id.starts_with("appstore") {
        return text("primaryGenreName")
            .or_else(|| text("genres_0_name"))
            .map(|g| {
                (
                    format!("appstore:{}", g.to_lowercase()),
                    g.to_owned(),
                    "appstore",
                )
            })
            .into_iter()
            .collect();
    }
    if let Some(scope) = source_id.strip_prefix("gumroad-") {
        // 监控范围本身就是桶：每个 Gumroad 范围对应一个分类或关键词。
        return vec![(format!("gumroad:{scope}"), scope.to_owned(), "gumroad")];
    }
    if source_id.starts_with("producthunt") {
        return text("title")
            .unwrap_or("")
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| (w.chars().count() >= 3 || *w == "ai") && !STOPWORDS.contains(w))
            .filter(|w| !w.chars().all(|c| c.is_ascii_digit()))
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|w| (format!("producthunt:{w}"), w, "producthunt"))
            .collect();
    }
    Vec::new()
}

fn title_of(finding: &Finding) -> String {
    ["name", "title", "full_name"]
        .iter()
        .find_map(|key| finding.payload[*key].as_str())
        .unwrap_or(&finding.item_key)
        .chars()
        .take(80)
        .collect()
}

#[derive(Default)]
struct Item {
    id: i64,
    kind: String,
    title: String,
    source_id: String,
    kinds: BTreeSet<String>,
    counters: BTreeMap<&'static str, f64>,
    rank: f64,
    price_changes: i64,
}

#[derive(Default)]
struct Bucket {
    label: String,
    platform: &'static str,
    items: BTreeMap<(String, String), Item>,
    previous: BTreeMap<(String, String), BTreeSet<String>>,
}

fn kind_counts<'a>(kinds: impl Iterator<Item = &'a BTreeSet<String>>) -> Value {
    let (mut items, mut new, mut changed, mut gone) = (0, 0, 0, 0);
    for set in kinds {
        items += 1;
        new += set.contains("new") as i64;
        changed += set.contains("changed") as i64;
        gone += set.contains("gone") as i64;
    }
    json!({"items": items, "new": new, "changed": changed, "gone": gone})
}

/// 纯函数：本周与上周的 findings → 分桶统计。`previous_comparable` 表示镜像
/// 是否覆盖完整的上周。
fn build_stats(current: &[Finding], previous: &[Finding], previous_comparable: bool) -> Value {
    let mut buckets: BTreeMap<String, Bucket> = BTreeMap::new();
    let mut bucketed = 0;
    for finding in current {
        let keys = bucket_keys(&finding.source_id, &finding.payload);
        bucketed += !keys.is_empty() as i64;
        for (key, label, platform) in keys {
            let bucket = buckets.entry(key).or_default();
            bucket.label = label;
            bucket.platform = platform;
            let item = bucket
                .items
                .entry((finding.source_id.clone(), finding.item_key.clone()))
                .or_default();
            // findings 按 id 升序，最后一条即该条目本周的最新状态。
            item.id = finding.id;
            item.kind = finding.kind.clone();
            item.title = title_of(finding);
            item.source_id = finding.source_id.clone();
            item.kinds.insert(finding.kind.clone());
            for counter in COUNTERS {
                if let Some(diff) = finding.delta[counter]["diff"].as_f64() {
                    *item.counters.entry(counter).or_default() += diff;
                }
            }
            item.rank += finding.delta["rank"]["diff"].as_f64().unwrap_or(0.0);
            item.price_changes += finding.delta["price_cents"].is_object() as i64;
        }
    }
    for finding in previous {
        for (key, _, _) in bucket_keys(&finding.source_id, &finding.payload) {
            // 只对本周仍有条目的桶保留上周对照；判断必须能引用本周条目。
            if let Some(bucket) = buckets.get_mut(&key) {
                bucket
                    .previous
                    .entry((finding.source_id.clone(), finding.item_key.clone()))
                    .or_default()
                    .insert(finding.kind.clone());
            }
        }
    }
    let mut qualified: Vec<_> = buckets
        .into_iter()
        .filter(|(_, b)| b.items.len() >= 2 || b.previous.len() >= 2)
        .collect();
    qualified.sort_by(|a, b| b.1.items.len().cmp(&a.1.items.len()).then(a.0.cmp(&b.0)));
    let omitted = qualified.len().saturating_sub(MAX_BUCKETS);
    let rendered: Vec<Value> = qualified
        .into_iter()
        .take(MAX_BUCKETS)
        .map(|(key, bucket)| {
            let mut metrics = serde_json::Map::new();
            for counter in COUNTERS {
                let sum: f64 = bucket
                    .items
                    .values()
                    .filter_map(|i| i.counters.get(counter))
                    .sum();
                if sum != 0.0 {
                    metrics.insert(counter.into(), json!(sum));
                }
            }
            let rank_up = bucket.items.values().filter(|i| i.rank < 0.0).count();
            let rank_down = bucket.items.values().filter(|i| i.rank > 0.0).count();
            let prices: i64 = bucket.items.values().map(|i| i.price_changes).sum();
            for (name, value) in [
                ("rank_up", rank_up as i64),
                ("rank_down", rank_down as i64),
                ("price_changes", prices),
            ] {
                if value != 0 {
                    metrics.insert(name.into(), json!(value));
                }
            }
            let mut evidence: Vec<&Item> = bucket.items.values().collect();
            let weight =
                |i: &Item| i.counters.values().map(|v| v.abs()).sum::<f64>() + i.rank.abs();
            evidence.sort_by(|a, b| weight(b).total_cmp(&weight(a)).then(b.id.cmp(&a.id)));
            let evidence: Vec<Value> = evidence
                .into_iter()
                .take(MAX_EVIDENCE)
                .map(|item| {
                    // 负的 rank 表示榜位上升；只列出确有变化的指标。
                    let mut changes = serde_json::Map::new();
                    for (counter, value) in item.counters.iter().filter(|(_, v)| **v != 0.0) {
                        changes.insert((*counter).into(), json!(value));
                    }
                    if item.rank != 0.0 {
                        changes.insert("rank".into(), json!(item.rank));
                    }
                    if item.price_changes > 0 {
                        changes.insert("price_changes".into(), json!(item.price_changes));
                    }
                    json!({"id": item.id, "kind": item.kind, "title": item.title,
                        "source_id": item.source_id, "metrics": changes})
                })
                .collect();
            json!({"key": key, "label": bucket.label, "platform": bucket.platform,
                "current": kind_counts(bucket.items.values().map(|i| &i.kinds)),
                "previous": kind_counts(bucket.previous.values()),
                "metrics": metrics, "evidence": evidence})
        })
        .collect();
    json!({"algorithm": ALGORITHM, "previous_comparable": previous_comparable,
        "totals": {"findings": current.len(), "bucketed": bucketed},
        "omitted_buckets": omitted, "buckets": rendered})
}

fn digits(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn check_verdict(verdict: &Value, bucket: &Value, comparable: bool) -> Result<()> {
    let kind = verdict["verdict"].as_str().unwrap_or("");
    ensure!(
        matches!(kind, "heating" | "cooling" | "flat"),
        "scout_weekly_invalid_verdict"
    );
    ensure!(comparable || kind == "flat", "scout_weekly_not_comparable");
    let allowed: Vec<i64> = bucket["evidence"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e["id"].as_i64())
        .collect();
    let cited = verdict["evidence"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("scout_weekly_no_evidence"))?;
    let mut seen = BTreeSet::new();
    ensure!(
        cited.iter().all(|id| id
            .as_i64()
            .is_some_and(|id| allowed.contains(&id) && seen.insert(id))),
        "scout_weekly_unknown_evidence"
    );
    ensure!(
        kind == "flat" || !cited.is_empty(),
        "scout_weekly_no_evidence"
    );
    let reason = verdict["reason"].as_str().unwrap_or("").trim();
    ensure!(
        !reason.is_empty() && reason.chars().count() <= 300,
        "scout_weekly_invalid_reason"
    );
    let known = digits(&bucket.to_string());
    ensure!(
        digits(reason).iter().all(|n| known.contains(n)),
        "scout_weekly_unsupported_number"
    );
    Ok(())
}

/// 整体形状错误直接失败；单条判断不合格则丢弃并计入 `rejected`。
pub(crate) fn accept(result: &Value, stats: &Value, judged: usize) -> Result<Value> {
    let verdicts = result["verdicts"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("scout_weekly_invalid_shape"))?;
    let coverage = result["coverage"].as_str().unwrap_or("").trim();
    ensure!(
        !coverage.is_empty()
            && coverage.chars().count() <= 400
            && verdicts.len() <= 4 * MAX_BUCKETS,
        "scout_weekly_invalid_shape"
    );
    let comparable = stats["previous_comparable"] == true;
    let buckets: Vec<&Value> = stats["buckets"]
        .as_array()
        .into_iter()
        .flatten()
        .take(judged)
        .collect();
    let mut seen = BTreeSet::new();
    let mut accepted = Vec::new();
    for verdict in verdicts {
        let key = verdict["bucket"].as_str().unwrap_or("");
        let valid = buckets
            .iter()
            .find(|b| b["key"] == key)
            .is_some_and(|bucket| check_verdict(verdict, bucket, comparable).is_ok());
        if valid && seen.insert(key.to_owned()) {
            accepted.push(json!({"bucket": key, "verdict": verdict["verdict"],
                "reason": verdict["reason"].as_str().unwrap_or("").trim(),
                "evidence": verdict["evidence"]}));
        }
    }
    Ok(json!({"verdicts": accepted, "coverage": coverage,
        "rejected": verdicts.len() - accepted.len(), "judged_buckets": judged}))
}

/// 最近一个完整周（周一至周日，本地日界）的周日与 UTC 窗口。
/// 周一 08:00 之前不生成；时区跳变取不到边界时本拍跳过。
fn due_week(now: DateTime<Local>) -> Option<(NaiveDate, [String; 3])> {
    let today = now.date_naive();
    let week_end = today - Duration::days(today.weekday().num_days_from_monday() as i64 + 1);
    let instant = |day: NaiveDate, hour: u32| {
        Local
            .from_local_datetime(&day.and_hms_opt(hour, 0, 0)?)
            .earliest()
    };
    if now < instant(week_end + Duration::days(1), 8)? {
        return None;
    }
    let iso = |at: DateTime<Local>| {
        at.with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::Millis, true)
    };
    Some((
        week_end,
        [
            iso(instant(week_end - Duration::days(13), 0)?),
            iso(instant(week_end - Duration::days(6), 0)?),
            iso(instant(week_end + Duration::days(1), 0)?),
        ],
    ))
}

fn load(store: &Store, from: &str, until: &str) -> Result<Vec<Finding>> {
    let mut query = store.connection.prepare(
        "SELECT id,source_id,kind,item_key,payload_json,delta_json FROM scout_findings_mirror
         WHERE detected_at>=?1 AND detected_at<?2 ORDER BY id LIMIT ?3",
    )?;
    let rows = query.query_map(params![from, until, MAX_FINDINGS], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, Option<String>>(5)?,
        ))
    })?;
    let mut findings = Vec::new();
    for row in rows {
        let (id, source_id, kind, item_key, payload, delta) = row?;
        findings.push(Finding {
            id,
            source_id,
            kind,
            item_key,
            payload: serde_json::from_str(&payload).unwrap_or(Value::Null),
            delta: delta
                .and_then(|d| serde_json::from_str(&d).ok())
                .unwrap_or(Value::Null),
        });
    }
    Ok(findings)
}

/// 为最近一个完整周建立统计行（幂等）。空周不建行。
fn ensure_report(store: &Store, now: DateTime<Local>) -> Result<bool> {
    let Some(settings) = store.scout_settings()? else {
        return Ok(false);
    };
    // 分页续传未完成（upper 仍在）时镜像不完整；旧版服务没有实例身份。
    let Some((instance, _, None)) = store.scout_cursor()? else {
        return Ok(false);
    };
    let Some((week_end, [previous_start, start, end])) = due_week(now) else {
        return Ok(false);
    };
    let synced = settings
        .last_polled_at
        .as_deref()
        .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
        .zip(DateTime::parse_from_rfc3339(&end).ok())
        .is_some_and(|(polled, end)| polled >= end);
    if !settings.enabled || !synced {
        return Ok(false);
    }
    let id = format!("{instance}:{week_end}");
    let exists: bool = store.connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM scout_weekly_reports WHERE id=?1)",
        [&id],
        |r| r.get(0),
    )?;
    if exists {
        return Ok(false);
    }
    let current = load(store, &start, &end)?;
    if current.is_empty() || current.len() as i64 >= MAX_FINDINGS {
        // 空周没有可说的；超过上限说明窗口被截断，不拿残缺数据出报告。
        return Ok(false);
    }
    let earliest: Option<String> = store.connection.query_row(
        "SELECT MIN(detected_at) FROM scout_findings_mirror",
        [],
        |r| r.get(0),
    )?;
    let comparable = earliest.is_some_and(|at| at.as_str() <= previous_start.as_str());
    let mut stats = build_stats(&current, &load(store, &previous_start, &start)?, comparable);
    stats["week_end"] = json!(week_end.to_string());
    // 没有成桶的赛道时不请求模型，直接记为已判断的空结果。
    let verdicts = stats["buckets"]
        .as_array()
        .is_some_and(Vec::is_empty)
        .then(|| {
            json!({"verdicts": [], "coverage": "", "rejected": 0, "judged_buckets": 0}).to_string()
        });
    Ok(store.connection.execute(
        "INSERT OR IGNORE INTO scout_weekly_reports
         (id,instance_id,week_end,window_start,window_end,algorithm,stats_json,verdicts_json,judged_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,CASE WHEN ?8 IS NULL THEN NULL ELSE datetime('now') END)",
        params![id, instance, week_end.to_string(), start, end, ALGORITHM, stats.to_string(), verdicts],
    )? == 1)
}

fn request(
    prompt: &str,
    language: &str,
    stats: &Value,
    buckets: usize,
) -> Vec<crate::ai::memory::ContextMessage> {
    let input = json!({"language": language, "week_end": stats["week_end"],
        "previous_comparable": stats["previous_comparable"],
        "buckets": stats["buckets"].as_array().map(|b| &b[..buckets.min(b.len())])});
    vec![
        crate::ai::memory::ContextMessage::new("system", prompt),
        crate::ai::memory::ContextMessage::new("user", input.to_string()),
    ]
}

/// 只为最新一份报告请求判断；至多三次，失败退避后保留统计。
fn judge(
    store: &Store,
    provider: &dyn crate::ai::provider::AiProvider,
    prompt: &str,
    language: &str,
) -> Result<bool> {
    let Some((id, stats)) = pending(store)? else {
        return Ok(false);
    };
    let owner = uuid::Uuid::new_v4().to_string();
    let claimed = store.connection.execute(
        "UPDATE scout_weekly_reports SET owner=?2,lease_until=unixepoch()+300,attempts=attempts+1
         WHERE id=?1 AND verdicts_json IS NULL AND attempts<3
           AND retry_after<=unixepoch() AND lease_until<unixepoch()",
        params![id, owner],
    )?;
    if claimed == 0 {
        return Ok(false);
    }
    let stats: Value = serde_json::from_str(&stats)?;
    let outcome = (|| -> Result<(Value, Option<String>, Option<crate::ai::provider::TokenUsage>)> {
        // 按真实序列化请求核对预算：放不下就从末尾（活跃度最低）减桶。
        let total = stats["buckets"].as_array().map_or(0, Vec::len);
        let mut judged = total;
        while judged > 0 && !provider.fits_request(&request(prompt, language, &stats, judged))? {
            judged -= 1;
        }
        ensure!(judged > 0, "scout_weekly_budget");
        let mut checked_at = std::time::Instant::now();
        let reply = provider.generate_observed(
            request(prompt, language, &stats, judged),
            None,
            &mut |event| {
                if matches!(event, crate::ai::provider::ProviderEvent::Poll)
                    && checked_at.elapsed().as_secs() >= 2
                {
                    checked_at = std::time::Instant::now();
                    ensure!(
                        store.connection.execute(
                            "UPDATE scout_weekly_reports SET lease_until=unixepoch()+300
                             WHERE id=?1 AND owner=?2 AND lease_until>unixepoch()",
                            params![id, owner],
                        )? == 1,
                        "scout_weekly_lease_lost"
                    );
                }
                Ok(())
            },
        )?;
        ensure!(reply.tool_calls.is_empty(), "scout_weekly_tools_forbidden");
        let body = reply
            .content
            .trim()
            .trim_start_matches("```json")
            .trim_end_matches("```")
            .trim();
        Ok((
            accept(&serde_json::from_str(body)?, &stats, judged)?,
            reply.model,
            reply.usage,
        ))
    })();
    match outcome {
        // 迟到结果隔离：租约已过期或已被别的执行者接手时不落库。
        Ok((verdicts, model, usage)) => store.connection.execute(
            "UPDATE scout_weekly_reports SET verdicts_json=?3,model=?4,prompt_tokens=?5,
               completion_tokens=?6,error=NULL,lease_until=0,judged_at=datetime('now')
             WHERE id=?1 AND owner=?2 AND verdicts_json IS NULL AND lease_until>unixepoch()",
            params![
                id,
                owner,
                verdicts.to_string(),
                model,
                usage.as_ref().map(|u| u.prompt_tokens as i64),
                usage.as_ref().map(|u| u.completion_tokens as i64),
            ],
        )?,
        Err(error) => store.connection.execute(
            "UPDATE scout_weekly_reports SET error=?3,lease_until=0,
               retry_after=unixepoch()+1800*attempts WHERE id=?1 AND owner=?2",
            params![id, owner, error.to_string()],
        )?,
    };
    Ok(true)
}

fn pending(store: &Store) -> Result<Option<(String, String)>> {
    let Some((instance, _, _)) = store.scout_cursor()? else {
        return Ok(None);
    };
    Ok(store
        .connection
        .query_row(
            "SELECT id,stats_json,verdicts_json IS NULL AND attempts<3
               AND retry_after<=unixepoch() AND lease_until<unixepoch()
             FROM scout_weekly_reports WHERE instance_id=?1 ORDER BY week_end DESC LIMIT 1",
            [instance],
            |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, bool>(2)?)),
        )
        .optional()?
        .filter(|(_, _, due)| *due)
        .map(|(id, stats, _)| (id, stats)))
}

/// 后台一拍：先确保统计行，再在有可用渠道时为最新报告请求一次判断。
pub(crate) fn tick(store: &Store) -> Result<bool> {
    let created = ensure_report(store, Local::now())?;
    if pending(store)?.is_none() {
        return Ok(created);
    }
    let language = store
        .prompt_language_preferences()?
        .instruction_locale
        .unwrap_or_else(|| "zh-Hans".into());
    let prompt = store.resolve_prompt(PROMPT_KEY, &language)?.revision.body;
    let Some(provider) = crate::ai::provider::active_first_provider_chain(store)? else {
        return Ok(created);
    };
    Ok(judge(store, provider.as_ref(), &prompt, &language)? || created)
}

/// 当前服务实例最近 12 份周报，新的在前。
pub(crate) fn reports(store: &Store) -> Result<Value> {
    let Some((instance, _, _)) = store.scout_cursor()? else {
        return Ok(json!([]));
    };
    let mut query = store.connection.prepare(
        "SELECT week_end,window_start,window_end,stats_json,verdicts_json,attempts,model,judged_at
         FROM scout_weekly_reports WHERE instance_id=?1 ORDER BY week_end DESC LIMIT 12",
    )?;
    let rows = query.query_map([instance], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, Option<String>>(7)?,
        ))
    })?;
    let mut items = Vec::new();
    for row in rows {
        let (week_end, start, end, stats, verdicts, attempts, model, judged_at) = row?;
        let status = match (&verdicts, attempts) {
            (Some(_), _) => "judged",
            (None, 3..) => "unavailable",
            _ => "pending",
        };
        items.push(
            json!({"week_end": week_end, "window_start": start, "window_end": end,
            "stats": serde_json::from_str::<Value>(&stats)?,
            "judgement": verdicts.map(|v| serde_json::from_str::<Value>(&v)).transpose()?,
            "status": status, "model": model, "judged_at": judged_at}),
        );
    }
    Ok(json!(items))
}

#[cfg(test)]
#[path = "weekly_tests.rs"]
mod tests;
