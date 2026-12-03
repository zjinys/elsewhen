//! Bounded source capture and user-confirmed commercial facts. No model or business writes.
use crate::storage::Store;
use anyhow::{Context, Result, ensure};
use rusqlite::params;
use serde_json::{Value, json};
use std::io::Read;

const MAX_BYTES: usize = 256 * 1024;
const MAX_CHARS: usize = 8000;

fn source_url(raw: &str) -> Result<reqwest::Url> {
    ensure!(raw.len() <= 4096, "scout_evidence_invalid_url");
    let mut url = reqwest::Url::parse(raw)?;
    ensure!(
        matches!(url.scheme(), "https" | "http")
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none(),
        "scout_evidence_invalid_url"
    );
    url.set_fragment(None);
    Ok(url)
}

pub(crate) fn collect(store: &Store, instance: &str, product: &str, url: &str) -> Result<Value> {
    collect_with(store, instance, product, url, |url| fetch_page(url, false))
}

pub(super) fn fetch_page(url: &reqwest::Url, json: bool) -> Result<(Vec<u8>, bool)> {
    let client = crate::http_proxy::with_outbound_proxy(reqwest::blocking::Client::builder())
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(20))
        .build()?;
    let response = client
        .get(url.clone())
        .header("User-Agent", "Elsewhen/0.8 Scout evidence reader")
        .send()?
        .error_for_status()?;
    ensure!(
        !response.status().is_redirection(),
        "scout_evidence_redirect"
    );
    let mime = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    ensure!(
        mime.contains("text/html")
            || mime.contains("text/plain")
            || mime.contains("application/xhtml")
            || (json && (mime.contains("application/json") || mime.contains("text/javascript"))),
        "scout_evidence_unsupported_content"
    );
    let mut bytes = Vec::new();
    response
        .take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    Ok((bytes, mime.contains("html")))
}

fn collect_with(
    store: &Store,
    instance: &str,
    product: &str,
    raw: &str,
    fetch: impl FnOnce(&reqwest::Url) -> Result<(Vec<u8>, bool)>,
) -> Result<Value> {
    collect_result_with(store, instance, product, raw, |url| {
        let (bytes, html) = fetch(url)?;
        ensure!(
            bytes.len() <= MAX_BYTES,
            "scout_evidence_response_too_large"
        );
        let decoded = String::from_utf8(bytes.clone()).context("scout_evidence_non_utf8")?;
        let text = if html {
            crate::ai::tool::html_to_text(&decoded)
        } else {
            decoded
        };
        let text = text.trim();
        ensure!(text.chars().count() >= 8, "scout_evidence_empty");
        let truncated = text.chars().count() > MAX_CHARS;
        let body: String = text.chars().take(MAX_CHARS).collect();
        Ok(
            json!({"body":body,"content_hash":super::research::token(&body),"parser_version":"scout-text-v1","observed_at":chrono::Utc::now().to_rfc3339(),"status":if truncated{"partial"}else{"complete"},"coverage":"single-page-excerpt","truncated":truncated,"response_bytes":bytes.len()}),
        )
    })
}

pub(super) fn collect_result_with(
    store: &Store,
    instance: &str,
    product: &str,
    raw: &str,
    fetch: impl FnOnce(&reqwest::Url) -> Result<Value>,
) -> Result<Value> {
    ensure!(
        !instance.is_empty()
            && instance.len() <= 512
            && !product.is_empty()
            && product.len() <= 2048,
        "research_identity_required"
    );
    let url = source_url(raw)?;
    let now = chrono::Utc::now().timestamp();
    // Reserve under the write lock; all attempts, including errors, consume budget.
    let tx = store.begin_write_transaction()?;
    store.connection.execute("UPDATE scout_evidence_requests SET status='failed',finished_at=?3,error='scout_evidence_interrupted' WHERE instance_id=?1 AND product_id=?2 AND status='running' AND started_at<=?4",params![instance,product,now,now-30])?;
    let (count, latest, oldest):(i64, Option<i64>, Option<i64>) = store.connection.query_row(
        "SELECT count(*),max(started_at),min(started_at) FROM scout_evidence_requests WHERE instance_id=?1 AND product_id=?2 AND started_at>?3",
        params![instance, product, now-86400], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    let running:bool = store.connection.query_row("SELECT EXISTS(SELECT 1 FROM scout_evidence_requests WHERE instance_id=?1 AND product_id=?2 AND status='running' AND started_at>?3)",params![instance,product,now-30],|r|r.get(0))?;
    if count >= 4 || running || latest.is_some_and(|t| now - t < 30) {
        if let Some(tx) = tx {
            tx.commit()?;
        }
        return Ok(
            json!({"status":"limited","reason":if count>=4{"daily_budget"}else{"cooldown"},"remaining":(4-count).max(0),"retry_after":if count>=4{(oldest.unwrap_or(now)+86400-now).max(1)}else{(latest.unwrap_or(now)+30-now).max(1)}}),
        );
    }
    let id = uuid::Uuid::new_v4().to_string();
    store.connection.execute("INSERT INTO scout_evidence_requests(id,instance_id,product_id,url,started_at,status) VALUES(?1,?2,?3,?4,?5,'running')",params![id,instance,product,url.as_str(),now])?;
    if let Some(tx) = tx {
        tx.commit()?;
    }
    let result = fetch(&url);

    let mut value = match result {
        Ok(v) => v,
        Err(e) => {
            json!({"request_id":id,"url":url.as_str(),"status":"failed","error":format!("{e:#}"),"remaining":3-count})
        }
    };
    value["request_id"] = json!(id);
    value["url"] = json!(url.as_str());
    value["remaining"] = json!(3 - count);
    store.connection.execute("UPDATE scout_evidence_requests SET finished_at=?2,status=?3,content_hash=?4,response_bytes=?5,error=?6,result_json=?7 WHERE id=?1 AND status='running'",params![id,chrono::Utc::now().timestamp(),value["status"].as_str(),value["content_hash"].as_str(),value["response_bytes"].as_i64(),value["error"].as_str(),value.to_string()])?;
    Ok(value)
}

pub(crate) fn coverage(store: &Store, instance: &str, product: &str) -> Result<Value> {
    let mut q=store.connection.prepare("SELECT id,url,started_at,status,error,result_json FROM scout_evidence_requests WHERE instance_id=?1 AND product_id=?2 ORDER BY started_at DESC,rowid DESC LIMIT 20")?;
    let rows=q.query_map(params![instance,product],|r|Ok(json!({"id":r.get::<_,String>(0)?,"url":r.get::<_,String>(1)?,"started_at":r.get::<_,i64>(2)?,"status":r.get::<_,String>(3)?,"error":r.get::<_,Option<String>>(4)?,"result":r.get::<_,Option<String>>(5)?.and_then(|v|serde_json::from_str::<Value>(&v).ok())})))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(
        json!({"requests":rows,"max_requests_per_day":4,"cooldown_seconds":30,"max_chars":MAX_CHARS,"max_response_bytes":MAX_BYTES,"coverage":"explicit-single-page-only"}),
    )
}

/// Exact source quotes bind manually confirmed structured facts to this captured version.
pub(super) fn validate_material(material: &mut Value) -> Result<()> {
    let body = material["body"]
        .as_str()
        .context("research_invalid_evidence")?;
    ensure!(
        (8..=MAX_CHARS).contains(&body.chars().count()),
        "research_invalid_evidence"
    );
    let url = source_url(material["url"].as_str().unwrap_or(""))?;
    let kind = material["type"].as_str().unwrap_or("other").to_owned();
    ensure!(
        matches!(kind.as_str(), "pricing" | "review" | "other"),
        "research_invalid_evidence_type"
    );
    for field in ["author", "language", "published_at", "original_id"] {
        ensure!(
            material[field].is_null()
                || material[field]
                    .as_str()
                    .is_some_and(|s| s.chars().count() <= 300),
            "research_invalid_evidence_metadata"
        );
    }
    if let Some(facts) = material.get("facts").filter(|v| !v.is_null()) {
        ensure!(facts.is_object(), "scout_facts_invalid");
        let quote = facts["quote"].as_str().unwrap_or("");
        ensure!(
            (8..=1000).contains(&quote.chars().count()) && body.contains(quote),
            "scout_facts_quote_missing"
        );
        match kind.as_str() {
            "pricing" => {
                ensure!(
                    facts
                        .as_object()
                        .unwrap()
                        .keys()
                        .all(|k| ["amount", "currency", "billing", "quote"].contains(&k.as_str())),
                    "scout_facts_invalid"
                );
                let amount = facts["amount"].as_str().unwrap_or("");
                let parsed = amount.parse::<f64>().ok();
                ensure!(
                    !amount.is_empty()
                        && amount.len() <= 24
                        && amount.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                        && amount.bytes().filter(|b| *b == b'.').count() <= 1
                        && parsed.is_some_and(|v| v.is_finite() && v >= 0.0),
                    "scout_price_invalid"
                );
                let currency = facts["currency"].as_str().unwrap_or("");
                ensure!(
                    currency.len() == 3 && currency.bytes().all(|b| b.is_ascii_uppercase()),
                    "scout_currency_invalid"
                );
                ensure!(
                    matches!(
                        facts["billing"].as_str(),
                        Some("unknown" | "free" | "once" | "month" | "year" | "usage")
                    ),
                    "scout_billing_invalid"
                );
                ensure!(
                    facts["billing"] != "free" || parsed == Some(0.0),
                    "scout_price_invalid"
                );
                // No conversion, revenue extrapolation or automatic interpretation of the quote.
            }
            "review" => {
                ensure!(
                    facts
                        .as_object()
                        .unwrap()
                        .keys()
                        .all(|k| ["rating", "best_rating", "quote"].contains(&k.as_str())),
                    "scout_facts_invalid"
                );
                ensure!(
                    !facts["rating"].is_null() || facts["best_rating"].is_null(),
                    "scout_rating_invalid"
                );
                if !facts["rating"].is_null() {
                    let rating = facts["rating"].as_f64().context("scout_rating_invalid")?;
                    let best = facts["best_rating"]
                        .as_f64()
                        .context("scout_rating_invalid")?;
                    ensure!(
                        best > 0.0 && best <= 100.0 && rating >= 0.0 && rating <= best,
                        "scout_rating_invalid"
                    );
                }
            }
            _ => anyhow::bail!("scout_facts_invalid"),
        }
    }
    material["content_hash"] = json!(super::research::token(body));
    material["url"] = json!(url.as_str());
    material["source_key"] = json!(super::research::token(
        &json!([
            url.as_str(),
            kind,
            material["original_id"],
            if material["original_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty())
            {
                Value::Null
            } else {
                material["author"].clone()
            }
        ])
        .to_string()
    ));
    material["contract_version"] = json!(1);
    if material.get("facts").is_some_and(|f| !f.is_null()) {
        material["facts_origin"] = json!(if material.get("platform_capture").is_some() {
            "platform-published-review"
        } else {
            "user-confirmed-source-claim"
        });
    }
    Ok(())
}

pub(super) fn validate_materials(store: &Store, value: &mut Value) -> Result<()> {
    let old = store
        .get_wiki_page(&super::research::identity(
            value["instance_id"].as_str().unwrap_or(""),
            value["product_id"].as_str().unwrap_or(""),
        ))?
        .map(|p| super::research::decode(&p.content_md))
        .transpose()?;
    let value_instance = value["instance_id"].as_str().unwrap_or("").to_owned();
    let value_product = value["product_id"].as_str().unwrap_or("").to_owned();
    if let Some(materials) = value.get_mut("materials") {
        let materials = materials
            .as_array_mut()
            .context("research_invalid_evidence")?;
        ensure!(materials.len() <= 20, "research_evidence_limit");
        let mut ids = std::collections::HashSet::new();
        let mut duplicates = std::collections::HashSet::new();
        let active_ids = materials
            .iter()
            .filter_map(|m| m["id"].as_str())
            .map(str::to_owned)
            .collect::<std::collections::HashSet<_>>();
        let mut replaced = std::collections::HashSet::new();
        for material in materials {
            let id = material["id"].as_str().unwrap_or("").to_owned();
            ensure!(
                !id.is_empty() && ids.insert(id.clone()),
                "research_invalid_evidence"
            );
            validate_material(material)?;
            let prior = old
                .as_ref()
                .and_then(|v| v["materials"].as_array())
                .and_then(|items| items.iter().find(|m| m["id"] == id));
            let predecessor = if prior.is_none() {
                if let Some(revision) = material.get("replaces") {
                    let previous_id = revision["id"]
                        .as_str()
                        .context("scout_evidence_revision_missing")?;
                    ensure!(
                        previous_id != id
                            && !active_ids.contains(previous_id)
                            && replaced.insert(previous_id.to_owned()),
                        "scout_evidence_revision_conflict"
                    );
                    let mut previous = old
                        .as_ref()
                        .and_then(|v| v["materials"].as_array())
                        .and_then(|items| items.iter().find(|m| m["id"] == previous_id))
                        .cloned()
                        .context("scout_evidence_revision_missing")?;
                    validate_material(&mut previous)?;
                    ensure!(
                        revision
                            == &json!({"id":previous_id,"content_hash":previous["content_hash"]}),
                        "scout_evidence_revision_changed"
                    );
                    Some(previous)
                } else {
                    None
                }
            } else {
                None
            };
            if prior.is_none() {
                if material.get("platform_capture").is_some() {
                    super::reviews::validate_import(
                        store,
                        material,
                        &value_instance,
                        &value_product,
                    )?;
                }
                if let Some(capture) = material.get("capture").filter(|v| !v.is_null()) {
                    // A synced predecessor is already trusted; only its exact source excerpt
                    // may inherit the capture without a device-local request record.
                    let inherited = predecessor.as_ref().is_some_and(|previous| {
                        previous["capture"] == *capture
                            && previous["url"] == material["url"]
                            && previous["body"]
                                .as_str()
                                .unwrap_or("")
                                .contains(material["body"].as_str().unwrap_or(""))
                    });
                    if !inherited {
                        let request = capture["request_id"]
                            .as_str()
                            .context("scout_evidence_capture_missing")?;
                        let raw: String=store.connection.query_row("SELECT result_json FROM scout_evidence_requests WHERE id=?1 AND instance_id=?2 AND product_id=?3 AND status IN ('complete','partial')",params![request,value_instance,value_product],|r|r.get(0)).context("scout_evidence_capture_missing")?;
                        let mut canonical: Value = serde_json::from_str(&raw)?;
                        let captured_body = canonical["body"].as_str().unwrap_or("").to_owned();
                        canonical.as_object_mut().unwrap().remove("body");
                        ensure!(
                            *capture == canonical
                                && material["url"] == canonical["url"]
                                && captured_body.contains(material["body"].as_str().unwrap_or("")),
                            "scout_evidence_capture_changed"
                        );
                    }
                }
            }
            let signature = json!([material["source_key"], material["content_hash"]]).to_string();
            ensure!(duplicates.insert(signature), "scout_evidence_duplicate");
            if let Some(prior) = old
                .as_ref()
                .and_then(|v| v["materials"].as_array())
                .and_then(|items| items.iter().find(|m| m["id"] == id))
            {
                let mut prior = prior.clone();
                validate_material(&mut prior)?;
                ensure!(prior == *material, "scout_evidence_version_changed");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Database {
        store: Store,
        path: std::path::PathBuf,
    }
    impl Database {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("scout-evidence-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).unwrap();
            Self {
                store: Store::open(&path.join("test.db")).unwrap(),
                path,
            }
        }
    }
    impl Drop for Database {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
    #[test]
    fn request_budget_cooldown_and_failure_survive_reopen() -> Result<()> {
        let db = Database::new();
        let failed = collect_with(
            &db.store,
            "instance",
            "product",
            "https://example.test/review",
            |_| anyhow::bail!("fixture unavailable"),
        )?;
        ensure!(failed["status"] == "failed");
        let limited = collect_with(
            &db.store,
            "instance",
            "product",
            "https://example.test/price",
            |_| panic!("cooldown must prevent network"),
        )?;
        ensure!(limited["reason"] == "cooldown");
        for n in 1..4 {
            db.store.connection.execute(
                "UPDATE scout_evidence_requests SET started_at=started_at-31",
                [],
            )?;
            let reopened = Store::open(&db.path.join("test.db"))?;
            let complete = collect_with(
                &reopened,
                "instance",
                "product",
                "https://example.test/price",
                |_| Ok((b"Price: USD 12 monthly".to_vec(), false)),
            )?;
            ensure!(complete["status"] == "complete" && complete["remaining"] == 3 - n);
        }
        db.store.connection.execute(
            "UPDATE scout_evidence_requests SET started_at=started_at-31",
            [],
        )?;
        let limited = collect_with(
            &db.store,
            "instance",
            "product",
            "https://example.test",
            |_| panic!("budget must prevent network"),
        )?;
        ensure!(limited["reason"] == "daily_budget");
        let history = coverage(&db.store, "instance", "product")?;
        ensure!(history["requests"].as_array().unwrap().len() == 4);
        ensure!(history["requests"].as_array().unwrap().iter().any(|r| {
            r["error"]
                .as_str()
                .is_some_and(|s| s.contains("fixture unavailable"))
        }));
        let another = collect_with(
            &db.store,
            "instance",
            "other-product",
            "https://example.test",
            |_| Ok((b"Separate product evidence".to_vec(), false)),
        )?;
        ensure!(another["status"] == "complete");
        Ok(())
    }
    #[test]
    fn bounded_capture_reports_partial_and_rejects_oversized_or_invalid_sources() -> Result<()> {
        let db = Database::new();
        let partial = collect_with(
            &db.store,
            "i",
            "long",
            "https://example.test/reviews",
            |_| Ok(("评".repeat(9000).into_bytes(), false)),
        )?;
        ensure!(
            partial["status"] == "partial"
                && partial["body"].as_str().unwrap().chars().count() == 8000
        );
        ensure!(
            partial["content_hash"]
                == super::super::research::token(partial["body"].as_str().unwrap())
        );
        let large = collect_with(&db.store, "i", "large", "https://example.test", |_| {
            Ok((vec![b'a'; MAX_BYTES + 1], false))
        })?;
        ensure!(
            large["status"] == "failed" && large["error"].as_str().unwrap().contains("too_large")
        );
        ensure!(collect_with(&db.store, "i", "bad", "file:///etc/passwd", |_| panic!()).is_err());
        ensure!(
            collect_with(
                &db.store,
                "i",
                "bad",
                "https://user:secret@example.test",
                |_| panic!()
            )
            .is_err()
        );
        Ok(())
    }
    #[test]
    fn explicit_price_and_review_fields_need_exact_version_quotes() -> Result<()> {
        let mut price = json!({"id":"p1","url":"https://example.test/pricing","type":"pricing","body":"Team plan costs USD 12 per month.","facts":{"amount":"12","currency":"USD","billing":"month","quote":"USD 12 per month"}});
        validate_material(&mut price)?;
        ensure!(price["content_hash"].is_string() && price["source_key"].is_string());
        let mut invalid = price.clone();
        invalid["facts"]["amount"] = json!("NaN");
        ensure!(validate_material(&mut invalid).is_err());
        let mut invalid = price.clone();
        invalid["facts"]["currency"] = json!("$");
        ensure!(validate_material(&mut invalid).is_err());
        let mut invalid = price.clone();
        invalid["facts"]["revenue"] = json!(1200);
        ensure!(validate_material(&mut invalid).is_err());
        let mut invalid = price.clone();
        invalid["facts"]["quote"] = json!("Fabricated source");
        ensure!(validate_material(&mut invalid).is_err());
        let mut review = json!({"id":"r1","url":"https://example.test/reviews","type":"review","author":"one user","original_id":"review-1","body":"Great tool but too expensive.","facts":{"rating":3,"best_rating":5,"quote":"too expensive"}});
        validate_material(&mut review)?;
        let mut missing = review.clone();
        missing["facts"].as_object_mut().unwrap().remove("rating");
        ensure!(validate_material(&mut missing).is_err());
        review["facts"]["rating"] = json!(6);
        ensure!(validate_material(&mut review).is_err());
        Ok(())
    }
    #[test]
    fn revisions_bind_the_removed_predecessor_and_survive_remote_capture_history() -> Result<()> {
        let db = Database::new();
        let mut capture = collect_with(&db.store, "i", "p", "https://example.test", |_| {
            Ok((b"The price is USD 12 monthly for teams.".to_vec(), false))
        })?;
        capture.as_object_mut().unwrap().remove("body");
        let first = db.store.save_scout_research(json!({"instance_id":"i","product_id":"p","state":"research","materials":[{"id":"one","url":"https://example.test/","type":"pricing","body":"The price is USD 12 monthly for teams.","capture":capture}]}), None)?;
        let mut revised = first.clone();
        revised["materials"][0]["id"] = json!("two");
        revised["materials"][0]["replaces"] =
            json!({"id":"one","content_hash":first["materials"][0]["content_hash"]});
        revised["materials"][0]["facts"] =
            json!({"amount":"12","currency":"USD","billing":"month","quote":"USD 12 monthly"});
        // A synced research document has a trusted predecessor but no local capture log.
        db.store
            .connection
            .execute("DELETE FROM scout_evidence_requests", [])?;
        let mut invalid = revised.clone();
        invalid["materials"][0]["replaces"]["content_hash"] = json!("invented");
        ensure!(
            db.store
                .save_scout_research(invalid, first["token"].as_str())
                .unwrap_err()
                .to_string()
                .contains("revision_changed")
        );
        let mut invalid = revised.clone();
        invalid["materials"]
            .as_array_mut()
            .unwrap()
            .push(first["materials"][0].clone());
        ensure!(
            db.store
                .save_scout_research(invalid, first["token"].as_str())
                .unwrap_err()
                .to_string()
                .contains("revision_conflict")
        );
        let saved = db
            .store
            .save_scout_research(revised, first["token"].as_str())?;
        ensure!(saved["materials"].as_array().unwrap().len() == 1);
        ensure!(saved["materials"][0]["replaces"]["id"] == "one");
        let mut third = saved.clone();
        third["materials"][0]["id"] = json!("three");
        third["materials"][0]["replaces"] =
            json!({"id":"two","content_hash":saved["materials"][0]["content_hash"]});
        third["materials"][0]["body"] = json!("USD 12 monthly for teams");
        let last = db
            .store
            .save_scout_research(third, saved["token"].as_str())?;
        // An old predecessor cannot be referenced again after the current version advanced.
        let mut stale = last.clone();
        stale["materials"][0]["id"] = json!("four");
        stale["materials"][0]["replaces"] =
            json!({"id":"one","content_hash":first["materials"][0]["content_hash"]});
        ensure!(
            db.store
                .save_scout_research(stale, last["token"].as_str())
                .unwrap_err()
                .to_string()
                .contains("revision_missing")
        );
        ensure!(
            db.store
                .list_wiki_revisions(last["slug"].as_str().unwrap())?
                .iter()
                .any(|(_, body, _)| body.contains("The price is USD 12 monthly for teams."))
        );
        Ok(())
    }
    #[test]
    fn changed_rating_or_author_cannot_duplicate_the_same_original_review() -> Result<()> {
        let db = Database::new();
        let first = json!({"id":"one","type":"review","url":"https://example.test/reviews","original_id":"review-1","author":"Alice","body":"The team plan is too expensive.","facts":{"quote":"too expensive","rating":2,"best_rating":5}});
        let mut second = first.clone();
        second["id"] = json!("two");
        second["author"] = json!("Alice B.");
        second["facts"]["rating"] = json!(3);
        let doc = json!({"instance_id":"i","product_id":"p","state":"research","materials":[first,second]});
        ensure!(
            db.store
                .save_scout_research(doc, None)
                .unwrap_err()
                .to_string()
                .contains("duplicate")
        );
        Ok(())
    }
    #[test]
    fn captured_evidence_must_be_a_verbatim_excerpt() -> Result<()> {
        let db = Database::new();
        let mut capture = collect_with(&db.store, "i", "p", "https://example.test", |_| {
            Ok((
                b"A source says the team plan costs USD 12 per month.".to_vec(),
                false,
            ))
        })?;
        capture.as_object_mut().unwrap().remove("body");
        let doc = json!({"instance_id":"i","product_id":"p","state":"research","materials":[{"id":"one","url":"https://example.test/","body":"This fabricated price is USD 99 per month.","capture":capture}]});
        ensure!(
            db.store
                .save_scout_research(doc.clone(), None)
                .unwrap_err()
                .to_string()
                .contains("capture_changed")
        );
        let mut excerpt = doc;
        excerpt["materials"][0]["body"] = json!("team plan costs USD 12 per month");
        db.store.save_scout_research(excerpt, None)?;
        Ok(())
    }
    #[test]
    fn exhausted_budget_recovers_expired_requests_and_reports_actual_wait() -> Result<()> {
        let db = Database::new();
        let now = chrono::Utc::now().timestamp();
        for n in 0..4 {
            db.store.connection.execute("INSERT INTO scout_evidence_requests(id,instance_id,product_id,url,started_at,status) VALUES(?1,'i','p','https://example.test',?2,'running')", params![n.to_string(),now-86300+n])?;
        }
        let limited = collect_with(&db.store, "i", "p", "https://example.test", |_| {
            panic!("budget must prevent network")
        })?;
        ensure!(limited["status"] == "limited");
        ensure!((95..=100).contains(&limited["retry_after"].as_i64().unwrap()));
        let history = coverage(&db.store, "i", "p")?;
        ensure!(
            history["requests"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["status"] == "failed")
        );
        Ok(())
    }
    #[test]
    fn saved_evidence_is_immutable_and_duplicate_versions_are_rejected() -> Result<()> {
        let db = Database::new();
        let mut doc = json!({"instance_id":"i","product_id":"p","state":"research","materials":[{"id":"one","type":"review","url":"https://example.test/review","body":"Too expensive for a small team.","original_id":"r-1"}]});
        let mut forged = doc.clone();
        forged["materials"][0]["capture"] = json!({"request_id":"another-product-or-missing"});
        ensure!(
            db.store
                .save_scout_research(forged, None)
                .unwrap_err()
                .to_string()
                .contains("capture_missing")
        );
        let saved = db.store.save_scout_research(doc.clone(), None)?;
        let token = saved["token"].as_str().unwrap();
        doc["materials"][0]["body"] = json!("Now the price is reasonable.");
        ensure!(
            db.store
                .save_scout_research(doc.clone(), Some(token))
                .unwrap_err()
                .to_string()
                .contains("version_changed")
        );
        doc["materials"][0]["id"] = json!("two");
        let mut next = db.store.save_scout_research(doc.clone(), Some(token))?;
        let duplicate = next["materials"][0].clone();
        next["materials"].as_array_mut().unwrap().push(duplicate);
        next["materials"][1]["id"] = json!("other-id");
        ensure!(
            db.store
                .save_scout_research(next.clone(), next["token"].as_str())
                .unwrap_err()
                .to_string()
                .contains("duplicate")
        );
        Ok(())
    }
}
