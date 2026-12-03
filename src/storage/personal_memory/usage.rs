//! Request provenance comes from the provider's serialized budget report, never
//! from today's memory list or a reconstruction of historical source bodies.
use super::*;

impl Store {
    pub(crate) fn save_memory_model_artifact(
        &self,
        owner: &str,
        purpose: &str,
        input: &str,
        reply: &crate::ai::provider::AiReply,
    ) -> Result<()> {
        let usage=reply.usage.as_ref().map(|u|json!({"prompt_tokens":u.prompt_tokens,"completion_tokens":u.completion_tokens,"total_tokens":u.total_tokens,"prompt_cached_tokens":u.prompt_cached_tokens}));
        let value = json!({"input":serde_json::from_str::<Value>(input)?,"content":reply.content,"reasoning_content":reply.reasoning_content,"model":reply.model,"usage":usage,"finish_reason":reply.finish_reason,"tool_calls":reply.tool_calls.iter().map(|t|json!({"id":t.id,"name":t.name,"arguments":t.arguments,"raw_arguments":t.raw_arguments})).collect::<Vec<_>>()});
        self.connection.execute("INSERT INTO personal_memory_model_artifacts(id,owner_id,purpose,input_hash,reply_json,created_at) VALUES(?1,?2,?3,?4,?5,?6)",params![uuid::Uuid::new_v4().to_string(),owner,purpose,hash(input),value.to_string(),now()])?;
        Ok(())
    }

    pub(crate) fn memory_usage_for_message(
        &self,
        conversation: &str,
        message: &str,
    ) -> Result<Value> {
        let belongs: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE id=?1 AND conversation_id=?2)",
            params![message, conversation],
            |r| r.get(0),
        )?;
        ensure!(belongs, "消息不属于此会话");
        let run:Option<(String,String)>=self.connection.query_row("SELECT id,status FROM chat_runs WHERE conversation_id=?1 AND (input_message_id=?2 OR final_message_id=?2) ORDER BY rowid DESC LIMIT 1",params![conversation,message],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        let Some((run, status)) = run else {
            return Ok(json!({"recorded":false,"attempts":[]}));
        };
        let mut query=self.connection.prepare("SELECT e.payload_json,q.status FROM chat_run_events e LEFT JOIN chat_run_requests q ON q.id=json_extract(e.payload_json,'$.request_id') AND q.run_id=e.run_id WHERE e.run_id=?1 AND e.kind='request_budget' ORDER BY e.sequence LIMIT 501")?;
        let rows = query
            .query_map([&run], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let truncated = rows.len() > 500;
        let reports = rows
            .into_iter()
            .take(500)
            .map(|(raw, status)| Ok((serde_json::from_str::<Value>(&raw)?, status)))
            .collect::<Result<Vec<_>>>()?;
        let mut attempts = Vec::new();
        for (index, (value, request_status)) in reports.iter().enumerate() {
            let request = value["request_id"].as_str().unwrap_or("");
            let last = !reports[index + 1..]
                .iter()
                .any(|(later, _)| later["request_id"] == request);
            let report = &value["report"];
            let transport = if report["outcome"] != "ready" {
                "not_sent"
            } else if request_status.as_deref() == Some("completed") && last && !truncated {
                "response_received"
            } else {
                "unknown"
            };
            let segments=report["segments"].as_array().into_iter().flatten().map(|row|json!({
                "segment":row["segment"],"tokens":row["tokens_after"],"omission_reason":row["omission_reason"],
                "selection":if row["tokens_after"].as_u64().unwrap_or(0)>0 && row["omission_reason"].is_null(){"included"}else{"omitted"}
            })).collect::<Vec<_>>();
            attempts.push(json!({"request_id":request,"attempt":value["attempt"],"model":report["model"],"transport":transport,"request_status":request_status,"segments":segments,"narrative_memory":value["narrative_memory"],"unlisted_segments":report["additional_segments"],"preliminary_omissions":report["preliminary_omissions"]}));
        }
        Ok(
            json!({"recorded":!attempts.is_empty(),"run_id":run,"run_status":status,"truncated":truncated,"attempts":attempts}),
        )
    }
}
