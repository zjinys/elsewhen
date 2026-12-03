use super::*;
use crate::ai::tool::ToolSpec;

pub(crate) fn restore(
    store: &Store,
    conversation: &str,
    context: &mut Vec<ContextMessage>,
    provider: &dyn AiProvider,
    provider_name: &str,
) -> Result<()> {
    let Some(run) = &store.chat_run_identity else {
        return Ok(());
    };
    let checkpoint = store.tool_checkpoint(&run.id)?;
    let mut covered = HashSet::new();
    if let Some((id, _)) = &checkpoint {
        let node = match store.summary_node_by_id(conversation, id) {
            Ok(Some(node)) => node,
            _ => {
                let spans: String = store.connection.query_row(
                    "SELECT spans_json FROM chat_summary_nodes WHERE id=?1 AND conversation_id=?2",
                    rusqlite::params![id, conversation],
                    |row| row.get(0),
                )?;
                let mut parts = Vec::new();
                for span in serde_json::from_str::<Vec<HistorySpan>>(&spans)? {
                    ensure!(
                        span.source == HistorySource::ToolExchange,
                        "工具检查点来源类型错误"
                    );
                    let exchange = store.saved_tool_exchange(conversation, &span.message_id)?;
                    ensure!(
                        exchange.basis == span.message_basis,
                        "工具检查点原始依据已变化"
                    );
                    ensure!(
                        span.start_char <= span.end_char
                            && span.end_char <= exchange.content.chars().count(),
                        "工具检查点范围错误"
                    );
                    let text = exchange
                        .content
                        .chars()
                        .skip(span.start_char)
                        .take(span.end_char - span.start_char)
                        .collect();
                    parts.push(LeafPart {
                        span,
                        role: "tool_exchange".into(),
                        created_at: exchange.created_at,
                        text,
                    });
                }
                let mut builder = Builder {
                    store,
                    conversation,
                    provider,
                    provider_name,
                    provider_basis: provider_name,
                    model: provider_name,
                    started: Instant::now(),
                    requests: 0,
                    cache_hits: 0,
                };
                let node = builder.build_parts(parts)?;
                store.install_tool_checkpoint(
                    conversation,
                    &run.id,
                    &node.id,
                    checkpoint.as_ref(),
                )?;
                node
            }
        };
        if node.id != *id {
            let old_identity = content_hash(id);
            context
                .retain(|message| message.segment.identity_hash.as_deref() != Some(&old_identity));
        }
        covered.extend(node.spans.iter().map(|span| span.message_id.clone()));
        let identity = content_hash(&node.id);
        if !context
            .iter()
            .any(|message| message.segment.identity_hash.as_deref() == Some(&identity))
        {
            context.push(summary_context(store, &node)?);
        }
    }
    let records = store.connection.prepare("SELECT id,call_json,result_json,status FROM chat_tool_exchanges WHERE run_id=?1 AND conversation_id=?2 ORDER BY sequence")?
        .query_map(rusqlite::params![run.id,conversation], |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,Option<String>>(2)?,row.get::<_,String>(3)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, call, result, status) in records {
        if covered.contains(&id)
            || context
                .iter()
                .any(|message| message.exchange_id.as_deref() == Some(&id))
        {
            continue;
        }
        if status == "started" {
            let mut message = ContextMessage::new(
                "system",
                format!("工具交换 {id} 的结果不明；不得重复执行写入，也不能声称成功。"),
            );
            message.exchange_id = Some(id);
            context.push(message);
            continue;
        }
        let exchange = store.saved_tool_exchange(conversation, &id)?;
        let dependencies = store.context_evidence("exchange", &id)?;
        if store.validate_context_evidence(&dependencies).is_err()
            || store.validate_exchange_memory(&exchange).is_err()
        {
            let mut message = ContextMessage::new(
                "system",
                format!(
                    "工具交换 {id} 的来源已失效，结果作为覆盖缺口省略；需要时重新检索合格来源，不得据此重复执行写入。"
                ),
            );
            message.exchange_id = Some(id);
            context.push(message);
            continue;
        }
        let call: serde_json::Value = serde_json::from_str(&call)?;
        let result: serde_json::Value = serde_json::from_str(&result.context("工具结果未保存")?)?;
        let call_id = call["id"].as_str().context("工具调用身份缺失")?.to_string();
        context.push(ContextMessage::assistant_with_tool_calls(
            String::new(),
            vec![crate::ai::tool::ToolCall {
                id: call_id.clone(),
                name: call["name"].as_str().context("工具名称缺失")?.into(),
                arguments: call["arguments"].clone(),
                raw_arguments: call["raw_arguments"].as_str().map(str::to_string),
            }],
            None,
        ));
        let mut message = ContextMessage::tool_result(
            call_id,
            result["content"]
                .as_str()
                .context("工具结果正文缺失")?
                .to_string(),
        );
        message.exchange_id = Some(exchange.id);
        message.evidence_dependencies = dependencies;
        context.push(message);
    }
    crate::ai::budget::validate_context_exchanges(context)?;
    Ok(())
}

pub(super) fn compact(
    store: &Store,
    conversation: &str,
    provider: &dyn AiProvider,
    provider_name: &str,
    context: &mut Vec<ContextMessage>,
    tools: Option<&[ToolSpec]>,
    model: &str,
) -> Result<()> {
    let started = Instant::now();
    let Some(run) = &store.chat_run_identity else {
        return Ok(());
    };
    let mut blocks = Vec::new();
    for (start, message) in context.iter().enumerate() {
        if message.role != "assistant" {
            continue;
        }
        let parsed;
        let calls = match message
            .tool_calls
            .as_ref()
            .filter(|calls| !calls.is_empty())
        {
            Some(calls) => calls,
            None => {
                parsed = crate::ai::conversation::parse_tool_call_envelope(&message.content).1;
                if parsed.is_empty() {
                    continue;
                }
                &parsed
            }
        };
        let end = start + 1 + calls.len();
        let Some(results) = context.get(start + 1..end) else {
            continue;
        };
        if results.iter().all(|result| {
            result.exchange_id.is_some() && result.segment.origin != SegmentOrigin::Rules
        }) && (message.tool_calls.is_none()
            || calls.iter().all(|call| {
                results
                    .iter()
                    .any(|result| result.tool_call_id.as_deref() == Some(&call.id))
            }))
        {
            blocks.push((start, end));
        }
    }
    if blocks.len() < 2 {
        return Ok(());
    }
    blocks.pop();
    let previous = store.tool_checkpoint(&run.id)?;
    let mut parts = Vec::new();
    for (start, end) in &blocks {
        for message in &context[start + 1..*end] {
            let exchange = store.completed_tool_exchange(
                conversation,
                message.exchange_id.as_deref().context("工具交换身份缺失")?,
            )?;
            let chars: Vec<_> = exchange.content.chars().collect();
            for (index, chunk) in chars.chunks(CHUNK_CHARS).enumerate() {
                parts.push(LeafPart {
                    span: HistorySpan {
                        source: HistorySource::ToolExchange,
                        message_id: exchange.id.clone(),
                        start_char: index * CHUNK_CHARS,
                        end_char: index * CHUNK_CHARS + chunk.len(),
                        message_basis: exchange.basis.clone(),
                        gap: None,
                    },
                    role: "tool_exchange".into(),
                    created_at: exchange.created_at.clone(),
                    text: chunk.iter().collect(),
                });
            }
        }
    }
    let mut builder = Builder {
        store,
        conversation,
        provider,
        provider_name,
        provider_basis: provider_name,
        model,
        started: Instant::now(),
        requests: 0,
        cache_hits: 0,
    };
    let mut node = builder.build_parts(parts)?;
    if let Some((id, _)) = &previous {
        let previous_node = store
            .summary_node_by_id(conversation, id)?
            .context("工具检查点来源已失效")?;
        node = builder.merge(&[previous_node, node], false)?;
    }
    let mut proposed = context.clone();
    let first = blocks[0].0;
    for (start, end) in blocks.into_iter().rev() {
        proposed.drain(start..end);
    }
    proposed.insert(first, summary_context(store, &node)?);
    if let Some((id, _)) = &previous {
        let identity = content_hash(id);
        proposed.retain(|message| message.segment.identity_hash.as_deref() != Some(&identity));
    }
    let before = provider
        .request_budget_report(context, tools)?
        .context("工具压缩预算缺失")?;
    let after = provider
        .request_budget_report(&proposed, tools)?
        .context("工具压缩预算缺失")?;
    if after.input_tokens_before >= before.input_tokens_before {
        return Ok(());
    }
    store.install_tool_checkpoint(conversation, &run.id, &node.id, previous.as_ref())?;
    *context = proposed;
    super::metrics::record(
        store,
        conversation,
        "tool_prefix",
        &before,
        &after,
        started.elapsed(),
    )?;
    Ok(())
}
