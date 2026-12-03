//! Explicit App Store review pages. A page is a bounded sample, never all reviews.
use crate::storage::Store;
use anyhow::{Context, Result, ensure};
use rusqlite::params;
use serde_json::{Value, json};

fn endpoint(product: &str, country: &str, page: u8) -> Result<reqwest::Url> {
    let identity: Vec<String> = serde_json::from_str(product)?;
    ensure!(
        identity.len() == 2
            && identity[0] == "appstore"
            && !identity[1].is_empty()
            && identity[1].len() <= 20
            && identity[1].bytes().all(|b| b.is_ascii_digit()),
        "scout_reviews_unsupported_product"
    );
    ensure!(
        country.len() == 2
            && country.bytes().all(|b| b.is_ascii_lowercase())
            && (1..=10).contains(&page),
        "scout_reviews_invalid_page"
    );
    Ok(reqwest::Url::parse(&format!(
        "https://itunes.apple.com/{country}/rss/customerreviews/page={page}/id={}/sortby=mostrecent/json",
        identity[1]
    ))?)
}

pub(crate) fn collect(
    store: &Store,
    instance: &str,
    product: &str,
    country: &str,
    page: u8,
) -> Result<Value> {
    collect_with(store, instance, product, country, page, |url| {
        Ok(super::evidence::fetch_page(url, true)?.0)
    })
}

fn collect_with(
    store: &Store,
    instance: &str,
    product: &str,
    country: &str,
    page: u8,
    fetch: impl FnOnce(&reqwest::Url) -> Result<Vec<u8>>,
) -> Result<Value> {
    let url = endpoint(product, country, page)?;
    super::evidence::collect_result_with(store, instance, product, url.as_str(), |url| {
        let bytes = fetch(url)?;
        ensure!(
            bytes.len() <= 256 * 1024,
            "scout_evidence_response_too_large"
        );
        let raw = String::from_utf8(bytes).context("scout_reviews_non_utf8")?;
        let mut result = match parse(&raw, product, country, page) {
            Ok(result) => result,
            Err(error) => {
                json!({"status":"failed","kind":"platform-reviews","platform":"appstore","country":country,"page":page,"error":format!("{error:#}")})
            }
        };
        result["raw_response"] = json!(raw);
        result["response_bytes"] = json!(raw.len());
        result["content_hash"] = json!(super::research::token(&raw));
        Ok(result)
    })
}

fn parse(raw: &str, product: &str, country: &str, page: u8) -> Result<Value> {
    let payload: Value = serde_json::from_str(raw)?;
    let feed = payload["feed"]
        .as_object()
        .context("scout_reviews_invalid_feed")?;
    let entries = match feed.get("entry") {
        None => &[][..],
        Some(Value::Array(items)) => items.as_slice(),
        _ => anyhow::bail!("scout_reviews_invalid_entries"),
    };
    ensure!(entries.len() <= 50, "scout_reviews_over_limit");
    let app_id: Vec<String> = serde_json::from_str(product)?;
    let observed = chrono::Utc::now().to_rfc3339();
    let mut reviews = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut skipped = 0;
    for entry in entries {
        let id = entry["id"]["label"].as_str().unwrap_or("");
        let text = entry["content"]["label"].as_str().unwrap_or("").trim();
        let title = entry["title"]["label"].as_str().unwrap_or("").trim();
        let author = entry["author"]["name"]["label"].as_str().unwrap_or("");
        let published = entry["updated"]["label"].as_str().unwrap_or("");
        let rating = entry["im:rating"]["label"]
            .as_str()
            .and_then(|s| s.parse::<u8>().ok());
        if id.is_empty()
            || id.len() > 100
            || !id.bytes().all(|b| b.is_ascii_digit())
            || text.chars().count() < 8
            || author.chars().count() > 300
            || published.chars().count() > 300
            || !rating.is_some_and(|r| (1..=5).contains(&r))
        {
            skipped += 1;
            continue;
        }
        if !seen.insert(id.to_owned()) {
            skipped += 1;
            continue;
        }
        // Bound each selected review so twenty reviews fit the research document budget.
        let full = if title.is_empty() {
            text.to_owned()
        } else {
            format!("{title}\n{text}")
        };
        let body: String = full.chars().take(500).collect();
        let quote: String = body.chars().take(400).collect();
        let mut material = json!({
            "id":super::research::token(&json!(["appstore",country,app_id[1],id,body,rating,published,author]).to_string()),
            "type":"review", "url":format!("https://apps.apple.com/{country}/app/id{}?see-all=reviews",app_id[1]),
            "body":body, "author":author, "published_at":published,"observed_at":observed,
            "original_id":format!("{country}:{id}"),"origin":"platform-review",
            "coverage":"recent-review-page", "truncated_import":full.chars().count()>1000,
            "platform_review_id":id,"storefront":country,"parser_version":"appstore-rss-v1",
            "facts":{"rating":rating,"best_rating":5,"quote":quote}
        });
        super::evidence::validate_material(&mut material)?;
        reviews.push(material);
    }
    // A nonempty unrecognized feed is a parser failure, not an empty review list.
    ensure!(
        entries.is_empty() || !reviews.is_empty(),
        "scout_reviews_no_usable_entries"
    );
    Ok(
        json!({"status":if skipped>0 || reviews.iter().any(|r|r["truncated_import"]==true){"partial"}else{"complete"},
        "kind":"platform-reviews","platform":"appstore","country":country,"page":page,
        "reviews":reviews,"skipped":skipped,"next_page":if entries.len()==50 && page<10{Some(page+1)}else{None},
        "coverage":"One most-recent storefront page only; not all reviews or independent buyers.",
        "parser_version":"appstore-rss-v1","observed_at":observed}),
    )
}

/// Selected platform fields must exactly match the persisted parser result.
pub(super) fn validate_import(
    store: &Store,
    material: &Value,
    instance: &str,
    product: &str,
) -> Result<()> {
    let reference = &material["platform_capture"];
    let id = reference["request_id"]
        .as_str()
        .context("scout_reviews_capture_missing")?;
    let raw: String = store.connection.query_row("SELECT result_json FROM scout_evidence_requests WHERE id=?1 AND instance_id=?2 AND product_id=?3 AND status IN ('complete','partial')", params![id,instance,product], |r|r.get(0)).context("scout_reviews_capture_missing")?;
    let result: Value = serde_json::from_str(&raw)?;
    let mut expected = result["reviews"]
        .as_array()
        .and_then(|items| items.iter().find(|r| r["id"] == material["id"]))
        .cloned()
        .context("scout_reviews_capture_changed")?;
    expected["platform_capture"] = json!({"request_id":id});
    if let Some(replaces) = material.get("replaces") {
        expected["replaces"] = replaces.clone();
    }
    super::evidence::validate_material(&mut expected)?;
    ensure!(expected == *material, "scout_reviews_capture_changed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(id: &str) -> Value {
        json!({"id":{"label":id},"content":{"label":"Useful tool but collaboration needs improvement."},"title":{"label":"Team use"},"author":{"name":{"label":"A reviewer"}},"updated":{"label":"2026-11-29T00:00:00Z"},"im:rating":{"label":"3"}})
    }
    #[test]
    #[ignore = "Explicit live public Apple endpoint acceptance; no personal database"]
    fn live_appstore_public_review_page() -> Result<()> {
        let path =
            std::env::temp_dir().join(format!("scout-live-reviews-{}.db", uuid::Uuid::new_v4()));
        let store = Store::open(&path)?;
        let result = collect(
            &store,
            "live-fixture",
            r#"["appstore","284882215"]"#,
            "us",
            1,
        )?;
        ensure!(
            matches!(result["status"].as_str(), Some("complete" | "partial")),
            "live review fetch failed: {}",
            result["error"]
        );
        ensure!(!result["reviews"].as_array().unwrap().is_empty());
        let materials = result["reviews"]
            .as_array()
            .unwrap()
            .iter()
            .take(20)
            .map(|review| {
                let mut review = review.clone();
                review["platform_capture"] = json!({"request_id":result["request_id"]});
                review
            })
            .collect::<Vec<_>>();
        let saved = store.save_scout_research(json!({"instance_id":"live-fixture","product_id":r#"["appstore","284882215"]"#,"state":"research","materials":materials}),None)?;
        ensure!(saved["materials"].as_array().unwrap().len() == 20);
        println!(
            "live App Store: {} reviews, status {}, skipped {}, next page {}",
            result["reviews"].as_array().unwrap().len(),
            result["status"],
            result["skipped"],
            result["next_page"]
        );
        // Exercise real pagination with the normal persistent cooldown intact.
        std::thread::sleep(std::time::Duration::from_secs(31));
        let next = collect(
            &store,
            "live-fixture",
            r#"["appstore","284882215"]"#,
            "us",
            2,
        )?;
        ensure!(
            matches!(next["status"].as_str(), Some("complete" | "partial")),
            "second page failed: {}",
            next["error"]
        );
        println!(
            "live App Store second page: {} reviews, status {}, page {}",
            next["reviews"].as_array().unwrap().len(),
            next["status"],
            next["page"]
        );
        drop(store);
        let _ = std::fs::remove_file(path);
        Ok(())
    }
    #[test]
    fn parser_preserves_identity_ratings_and_partial_coverage() -> Result<()> {
        let product = r#"["appstore","123"]"#;
        let mut entries = (0..50).map(|n| entry(&n.to_string())).collect::<Vec<_>>();
        entries[1] = entries[0].clone();
        let parsed = parse(
            &json!({"feed":{"entry":entries}}).to_string(),
            product,
            "us",
            1,
        )?;
        ensure!(
            parsed["reviews"].as_array().unwrap().len() == 49
                && parsed["skipped"] == 1
                && parsed["next_page"] == 2
                && parsed["status"] == "partial"
        );
        ensure!(parsed["reviews"][0]["facts"]["rating"] == 3);
        ensure!(parse("{}", product, "us", 1).is_err());
        ensure!(parse(r#"{"feed":{"entry":[{}]}}"#, product, "us", 1).is_err());
        ensure!(endpoint(r#"["chrome","123"]"#, "us", 1).is_err());
        ensure!(endpoint(product, "us/evil", 1).is_err());
        ensure!(endpoint(product, "us", 11).is_err());
        Ok(())
    }
    #[test]
    fn malformed_response_is_preserved_and_empty_feed_is_explicit() -> Result<()> {
        let path =
            std::env::temp_dir().join(format!("scout-reviews-errors-{}.db", uuid::Uuid::new_v4()));
        let store = Store::open(&path)?;
        let product = r#"["appstore","123"]"#;
        let failed = collect_with(&store, "i", product, "us", 1, |_| Ok(b"{bad json".to_vec()))?;
        ensure!(failed["status"] == "failed" && failed["raw_response"] == "{bad json");
        let empty = parse(r#"{"feed":{}}"#, product, "us", 1)?;
        ensure!(empty["reviews"].as_array().unwrap().is_empty() && empty["next_page"].is_null());
        let mut long = entry("1");
        long["content"]["label"] = json!("评".repeat(5000));
        let partial = parse(
            &json!({"feed":{"entry":[long]}}).to_string(),
            product,
            "us",
            1,
        )?;
        ensure!(
            partial["status"] == "partial"
                && partial["reviews"][0]["body"]
                    .as_str()
                    .unwrap()
                    .chars()
                    .count()
                    == 500
        );
        drop(store);
        let _ = std::fs::remove_file(path);
        Ok(())
    }
    #[test]
    fn batch_results_persist_and_imports_reject_forged_fields() -> Result<()> {
        let path = std::env::temp_dir().join(format!("scout-reviews-{}.db", uuid::Uuid::new_v4()));
        let store = Store::open(&path)?;
        let product = r#"["appstore","123"]"#;
        let batch = collect_with(&store, "i", product, "us", 1, |_| {
            Ok(json!({"feed":{"entry":[entry("1"),entry("2")]}})
                .to_string()
                .into_bytes())
        })?;
        ensure!(
            collect_with(&store, "i", product, "us", 2, |_| panic!("cooldown")).unwrap()["status"]
                == "limited"
        );
        let mut material = batch["reviews"][0].clone();
        material["platform_capture"] = json!({"request_id":batch["request_id"]});
        let mut doc = json!({"instance_id":"i","product_id":product,"state":"research","materials":[material]});
        let mut forged = doc.clone();
        forged["materials"][0]["facts"]["rating"] = json!(5);
        ensure!(store.save_scout_research(forged, None).is_err());
        let saved = store.save_scout_research(doc.clone(), None)?;
        ensure!(saved["materials"][0]["facts_origin"] == "platform-published-review");
        store.connection.execute(
            "UPDATE scout_evidence_requests SET started_at=started_at-31",
            [],
        )?;
        let mut updated_entry = entry("1");
        updated_entry["im:rating"]["label"] = json!("4");
        let update = collect_with(&store, "i", product, "us", 2, |_| {
            Ok(json!({"feed":{"entry":[updated_entry]}})
                .to_string()
                .into_bytes())
        })?;
        let mut revised = update["reviews"][0].clone();
        revised["platform_capture"] = json!({"request_id":update["request_id"]});
        revised["replaces"] = json!({"id":saved["materials"][0]["id"],"content_hash":saved["materials"][0]["content_hash"]});
        let updated = store.save_scout_research(json!({"instance_id":"i","product_id":product,"state":"research","materials":[revised]}),saved["token"].as_str())?;
        ensure!(updated["materials"][0]["facts"]["rating"] == 4);
        ensure!(updated["materials"].as_array().unwrap().len() == 1);

        doc["instance_id"] = json!("other");
        ensure!(store.save_scout_research(doc, None).is_err());
        ensure!(super::super::evidence::coverage(&store,"i",product)?["requests"][0]["result"]["raw_response"].is_string());
        drop(store);
        let _ = std::fs::remove_file(path);
        Ok(())
    }
}
