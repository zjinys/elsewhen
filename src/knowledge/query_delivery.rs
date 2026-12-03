//! Commit a reviewed long query as a sourced reference page and short reply.
use super::*;

/// Cheap local discovery before provider work. Keep ordinary short queries in
/// the foreground; missing summaries for a broad set or a long source detach.
pub(crate) fn should_background(store: &Store, question: &str) -> Result<bool> {
    if !crate::ai::conversation::knowledge_query_intent(question) {
        return Ok(false);
    }
    let hits = select::select_summary_candidate_page(
        store,
        &question.chars().take(300).collect::<String>(),
        0,
    )?
    .0;
    if hits.len() >= 6 {
        return Ok(true);
    }
    for hit in hits {
        if store
            .get_wiki_page(&hit.citation.page_slug)?
            .is_some_and(|page| page.content_md.chars().count() > 12000)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Citation validation normalizes presentation after the agent review. Retain
/// that exact final-body identity, never mint a new review for changed advice.
pub(crate) fn authorize(
    store: &Store,
    conversation: &str,
    reviewed: &str,
    rendered: &str,
) -> Result<()> {
    let rows=store.connection.prepare("SELECT task_key,payload FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query' AND status='completed' AND json_extract(payload,'$.conversation_id')=?1 AND json_extract(payload,'$.answer_review.answer_hash')=?2 AND (?3 IS NULL OR json_extract(payload,'$.request_message_id')=?3)")?
        .query_map(params![conversation,content_hash(reviewed),super::background_query::request_message(store)?],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (key, raw) in rows {
        let mut state: serde_json::Value = serde_json::from_str(&raw)?;
        if state["answer_validation"] != "model_review_passed" {
            continue;
        }
        super::delivery_contract::validate_review(store, &state)?;
        if super::delivery_contract::from_state(store, &state)?.is_some() {
            anyhow::ensure!(reviewed == rendered, "background_delivery_body_changed");
        }
        super::background_query::check(store)?;
        state["delivery_content_hash"] = content_hash(rendered).into();
        state["delivery_review_hash"] = state["answer_review"]["answer_hash"].clone();
        store.connection.execute("UPDATE knowledge_synthesis_checkpoints SET payload=?2 WHERE task_key=?1 AND node_key='task'",
            params![key,state.to_string()])?;
    }
    Ok(())
}

/// Caller holds the background completion transaction, including staged delivery.
/// This is an authorized query artifact, not an endorsement of any source.
pub(crate) fn publish_in_tx(
    store: &Store,
    conversation: &str,
    content: &str,
) -> Result<Option<String>> {
    anyhow::ensure!(
        !store.connection.is_autocommit(),
        "query_delivery_requires_transaction"
    );
    let rows=store.connection.prepare("SELECT task_key,payload FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query' AND status='completed' AND json_extract(payload,'$.conversation_id')=?1 AND json_extract(payload,'$.delivery_content_hash')=?2 AND (?3 IS NULL OR json_extract(payload,'$.request_message_id')=?3) ORDER BY updated_at DESC LIMIT 1")?
        .query_map(params![conversation,content_hash(content),super::background_query::request_message(store)?],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let Some((key, raw)) = rows.into_iter().next() else {
        return Ok(None);
    };
    let mut task: serde_json::Value = serde_json::from_str(&raw)?;
    let sources = task["consumed_sources"]
        .as_array()
        .context("query_delivery_sources_missing")?;
    if task["answer_validation"] != "model_review_passed" {
        return Ok(None);
    }
    super::delivery_contract::validate_review(store, &task)?;
    super::background_query::check(store)?;
    anyhow::ensure!(
        task["delivery_review_hash"] == task["answer_review"]["answer_hash"],
        "query_delivery_review_changed"
    );
    let mut current = Vec::new();
    for source in sources {
        let slug = source["page_slug"]
            .as_str()
            .context("query_delivery_source_invalid")?;
        let page = store
            .get_wiki_page(slug)?
            .context("query_delivery_source_missing")?;
        let citation =
            select::citation_for_page_explicit(store, &page, "长查询产物实际依据".into(), 0)?
                .context("query_delivery_source_ineligible")?;
        anyhow::ensure!(
            citation.content_hash == source["content_hash"]
                && serde_json::to_value(&citation.sources)? == source["sources"],
            "query_delivery_source_changed"
        );
        current.push(citation);
    }
    let identity =
        content_hash(&serde_json::json!([key, task["answer_review"]["answer_hash"]]).to_string());
    let slug = format!("query-result-{}", &identity[..20]);
    let english = super::delivery_contract::from_state(store, &task)?
        .map(|contract| contract.output_language.starts_with("en"))
        .unwrap_or_else(|| crate::language::runtime_ui_locale().starts_with("en"));
    let question = task["original_question"]
        .as_str()
        .context("query_delivery_question_missing")?;
    let title = if english {
        format!(
            "Knowledge query: {}",
            question.chars().take(90).collect::<String>()
        )
    } else {
        format!(
            "知识查询整理：{}",
            question.chars().take(90).collect::<String>()
        )
    };
    let count = current.len();
    let header = if english {
        format!(
            "Generated reference from {count} selected sources. This is a synthesis of generated summaries and any identified original excerpts; it does not establish exhaustive library coverage or source endorsement."
        )
    } else {
        format!(
            "生成的参考知识：基于本任务入选的{count}篇资料及实际补读范围整理，不代表全库穷尽、完整逐字原文或对来源的认可。"
        )
    };
    if let Some(page) = store.get_wiki_page(&slug)? {
        anyhow::ensure!(
            page.status != "archived" && page.opinion.as_deref() != Some("reject"),
            "query_delivery_artifact_unavailable"
        );
        // A redelivery never overwrites a human edit or previously saved body.
    } else {
        let events = current
            .iter()
            .flat_map(|source| source.event_ids.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let page = store
            .upsert_wiki_page_in_tx(
                &crate::storage::WikiPageDraft {
                    slug: slug.clone(),
                    title: title.clone(),
                    kind: "query_result".into(),
                    summary: header.clone(),
                    content_md: format!("{header}\n\n{content}"),
                    tags: vec!["查询整理".into()],
                    source_event_ids: events,
                    source_url: None,
                    status: "active".into(),
                    reason: "用户授权的长知识查询产物".into(),
                },
                crate::storage::ContentPolicy::PreserveHumanEdits,
            )?
            .page;
        let snapshots = current
            .iter()
            .flat_map(|source| source.sources.iter().map(|item| item.snapshot_id.clone()))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        store.bind_page_sources(&page.id, &snapshots)?;
        dependencies::bind_explicit_query(
            store,
            &page.id,
            &current
                .iter()
                .map(|source| source.page_slug.clone())
                .collect::<Vec<_>>(),
        )?;
        store.connection.execute("INSERT INTO knowledge_metadata(page_id,applicable_when,strength) VALUES(?1,?2,'reference')",
            params![page.id,header])?;
        store.sync_record_wiki_page(&page.id, false)?;
    }
    let digest = super::answer_statements::body(content)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .take(3)
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(300)
        .collect::<String>();
    task["result_page"] =
        serde_json::json!({"slug":slug,"content_hash":content_hash(content),"source_count":count});
    store.connection.execute("UPDATE knowledge_synthesis_checkpoints SET payload=?2 WHERE task_key=?1 AND node_key='task'",params![key,task.to_string()])?;
    Ok(Some(if english {
        format!(
            "Completed the knowledge query using {count} selected sources and saved [[{slug}|{title}]].\n\n{digest}\n\nThe page contains the full synthesis, source references and limitations."
        )
    } else {
        format!(
            "已根据{count}篇入选资料完成整理，并生成知识页《{title}》 [[{slug}]]。\n\n{digest}\n\n完整内容、来源与适用限制见知识页。"
        )
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture {
        store: Store,
        dir: std::path::PathBuf,
        conversation: String,
        input: String,
        slug: String,
        answer: String,
    }
    impl Fixture {
        fn new(status: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("query-delivery-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            let store = Store::open(&dir.join("test.db")).unwrap();
            let conversation = store.create_conversation(None, None).unwrap();
            let input = store
                .send_message(&conversation, "user", "根据知识库整理运营教程", None)
                .unwrap();
            let page = crate::wiki::save_text_page(
                "运营个案：验证受众，发布后复盘。限制：不得刷粉。",
                Some("运营资料"),
                &[],
                &store,
            )
            .unwrap();
            store
                .connection
                .execute(
                    "UPDATE wiki_pages SET opinion=NULL WHERE slug=?1",
                    [&page.slug],
                )
                .unwrap();
            let citation = select::citation_for_page_explicit(&store, &page, "explicit".into(), 0)
                .unwrap()
                .unwrap();
            let answer = "依据入选资料生成的教程：先验证受众，再发布并复盘，不得刷粉。".to_owned();
            let task = serde_json::json!({"conversation_id":conversation,"request_message_id":input,"original_question":"根据知识库整理运营教程",
                "status":status,"requests":10,"answer_validation":"model_review_passed",
                "answer_review":{"answer_hash":content_hash(&answer)},
                "consumed_sources":[{"page_slug":page.slug,"content_hash":citation.content_hash,"sources":citation.sources}]});
            store.connection.execute("INSERT INTO knowledge_synthesis_checkpoints(task_key,node_key,node_type,content_hash,payload,status,updated_at) VALUES('fixture','task','knowledge-query','fixture',?1,?2,?3)",
                params![task.to_string(),status,chrono::Utc::now().to_rfc3339()]).unwrap();
            Self {
                store,
                dir,
                conversation,
                input,
                slug: page.slug,
                answer,
            }
        }
        fn publish(&self) -> Result<String> {
            let tx = self.store.begin_write_transaction()?.unwrap();
            let summary = publish_in_tx(&self.store, &self.conversation, &self.answer)?
                .context("not authorized")?;
            self.store.insert_message_with_kind(
                &self.conversation,
                "assistant",
                &summary,
                None,
                Some(&self.input),
                "background_result",
                Some("fixture"),
            )?;
            tx.commit()?;
            Ok(summary)
        }
        fn authorize(&self) {
            authorize(&self.store, &self.conversation, &self.answer, &self.answer).unwrap();
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn completed_long_query_commits_one_reference_page_and_one_summary_without_endorsing_inputs() {
        let f = Fixture::new("completed");
        f.authorize();
        let summary = f.publish().unwrap();
        assert!(summary.contains("生成知识页"));
        let pages = f.store.list_wiki_pages(Some("query_result"), None).unwrap();
        assert_eq!(pages.len(), 1);
        assert!(pages[0].content_md.contains(&f.answer));
        assert!(pages[0].content_md.contains("生成的参考知识"));
        assert_eq!(
            f.store.page_source_snapshots(&pages[0].slug).unwrap().len(),
            1
        );
        assert_eq!(
            f.store.knowledge_metadata(&pages[0].slug).unwrap().strength,
            "reference"
        );
        assert!(
            f.store
                .knowledge_metadata(&pages[0].slug)
                .unwrap()
                .confirmed_at
                .is_none()
        );
        assert!(
            f.store
                .get_wiki_page(&f.slug)
                .unwrap()
                .unwrap()
                .opinion
                .is_none()
        );
        assert!(
            !select::participating(&pages[0]),
            "saving an explicit-read query result cannot launder unendorsed sources into automatic recall"
        );
        assert!(
            select::citation_for_page_explicit(&f.store, &pages[0], "explicit".into(), 0)
                .unwrap()
                .is_some()
        );
        let edited = f
            .store
            .save_wiki_page_content(&pages[0].slug, "人工修订的正文", "human", None)
            .unwrap();
        let tx = f.store.begin_write_transaction().unwrap().unwrap();
        assert!(
            publish_in_tx(&f.store, &f.conversation, &f.answer)
                .unwrap()
                .is_some()
        );
        tx.commit().unwrap();
        assert_eq!(
            f.store
                .get_wiki_page(&edited.slug)
                .unwrap()
                .unwrap()
                .content_md,
            "人工修订的正文"
        );
    }

    #[test]
    fn partial_unreviewed_and_changed_answers_never_create_completed_artifacts() {
        for case in ["partial", "wrong_answer", "revoked"] {
            let f = Fixture::new(if case == "partial" {
                "partial"
            } else {
                "completed"
            });
            f.authorize();
            if case == "revoked" {
                f.store
                    .connection
                    .execute(
                        "UPDATE wiki_pages SET opinion='reject' WHERE slug=?1",
                        [&f.slug],
                    )
                    .unwrap();
            }
            let tx = f.store.begin_write_transaction().unwrap().unwrap();
            let result = publish_in_tx(
                &f.store,
                &f.conversation,
                if case == "wrong_answer" {
                    "another answer"
                } else {
                    &f.answer
                },
            );
            if case == "revoked" {
                assert!(result.is_err());
            } else {
                assert!(result.unwrap().is_none());
            }
            drop(tx);
            assert!(
                f.store
                    .list_wiki_pages(Some("query_result"), None)
                    .unwrap()
                    .is_empty()
            );
        }
    }

    #[test]
    fn result_depends_on_unendorsed_source_page_version_and_rejection() {
        for change in ["edit", "reject"] {
            let f = Fixture::new("completed");
            f.authorize();
            f.publish().unwrap();
            let page = f
                .store
                .list_wiki_pages(Some("query_result"), None)
                .unwrap()
                .remove(0);
            assert!(!dependencies::stale(&f.store, &page.id).unwrap());
            if change == "edit" {
                // Simulate an upstream source refresh, not a user edit of an
                // immutable imported material through the public editor.
                f.store
                    .connection
                    .execute(
                        "UPDATE wiki_pages SET content_md='来源刷新后更改了适用范围' WHERE slug=?1",
                        [&f.slug],
                    )
                    .unwrap();
            } else {
                f.store
                    .connection
                    .execute(
                        "UPDATE wiki_pages SET opinion='reject' WHERE slug=?1",
                        [&f.slug],
                    )
                    .unwrap();
            }
            assert!(dependencies::stale(&f.store, &page.id).unwrap());
            assert!(
                select::citation_for_page_explicit(&f.store, &page, "explicit".into(), 0)
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[test]
    fn notification_failure_rolls_back_page_and_sources() {
        let f = Fixture::new("completed");
        f.authorize();
        f.store.connection.execute_batch("CREATE TRIGGER reject_delivery_notice BEFORE INSERT ON messages WHEN NEW.role='assistant' BEGIN SELECT RAISE(ABORT,'synthetic message failure'); END;").unwrap();
        assert!(f.publish().is_err());
        assert!(
            f.store
                .list_wiki_pages(Some("query_result"), None)
                .unwrap()
                .is_empty()
        );
        f.store
            .connection
            .execute_batch("DROP TRIGGER reject_delivery_notice")
            .unwrap();
        f.publish().unwrap();
        assert_eq!(
            f.store
                .list_wiki_pages(Some("query_result"), None)
                .unwrap()
                .len(),
            1
        );
    }
}
