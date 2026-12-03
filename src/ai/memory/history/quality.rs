//! Explicit, persistent synthetic comparison; ordinary tests never call a model.
use super::tests::{Fixture, Scenario};
use super::*;
use crate::ai::{
    memory::{MemoryProvider, SimpleMemory},
    provider::{AiProvider, OpenAiCompatibleConfig, OpenAiCompatibleProvider},
};
use serde_json::json;
use std::io::Write;

#[test]
#[ignore = "explicit live-model authorization and persistent ELSEWHEN_MEMORY_EVAL_OUTPUT required"]
fn real_model_memory_equal_budget_acceptance() {
    let output = std::env::var_os("ELSEWHEN_MEMORY_EVAL_OUTPUT")
        .expect("Choose a persistent JSONL output path before any paid request");
    // Never overwrite a prior evaluation. Each returned artifact is flushed before
    // continuing, including partial/invalid answers, reasoning and usage.
    let mut report = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)
        .unwrap();
    let mut config: OpenAiCompatibleConfig = serde_json::from_str(
        &std::env::var("ELSEWHEN_ACCEPTANCE_PROVIDER_JSON")
            .expect("Pass explicitly authorized provider configuration"),
    )
    .unwrap();
    config.context_window = Some(config.context_window.unwrap_or(32768).min(32768));
    config.temperature = 0.0;
    let model = config.model.clone();
    let window = config.context_window;
    let provider = OpenAiCompatibleProvider::new(config)
        .unwrap()
        .with_output_reserve(1024);
    compare(&provider, &mut report, &model, window).unwrap();
}

fn compare(
    provider: &dyn AiProvider,
    report: &mut std::fs::File,
    model: &str,
    window: Option<u32>,
) -> anyhow::Result<()> {
    let scenarios: Vec<Scenario> = serde_json::from_str(include_str!(
        "../../../../docs/testing/fixtures/pes-memory-history-v1.json"
    ))
    .unwrap();
    let run = uuid::Uuid::new_v4().to_string();
    for scenario in scenarios {
        let fixture = Fixture::new();
        for [role, content] in &scenario.history {
            let input = fixture.say(role, content);
            if scenario.withdrawn && role == "user" {
                fixture.withdraw(&input, content);
            }
        }
        for i in 0..5 {
            fixture.say("user", &format!("午间散步随手记第{i}条"));
            fixture.say("assistant", "收到这条日常记录。");
        }
        fixture.say("user", &scenario.query);
        let baseline = SimpleMemory::new(1)
            .prepare_context(&fixture.conversation, &fixture.store)
            .unwrap();
        let mut recalled = baseline.clone();
        refresh(&fixture.store, &fixture.conversation, &mut recalled);
        for (variant, messages) in [("current_window", baseline), ("history_recall", recalled)] {
            let recorded_messages: Vec<_> = messages
                .iter()
                .map(|m| json!({"role":m.role,"content":m.content}))
                .collect();
            let request_hash = crate::storage::sync::hash(
                serde_json::to_string(&recorded_messages)
                    .unwrap()
                    .as_bytes(),
            );
            let started = std::time::Instant::now();
            let fits = provider.fits_request(&messages)?;
            let result = if fits {
                provider.generate_reply_with_tools(messages.clone(), None)
            } else {
                Err(anyhow::anyhow!(
                    "fixed evaluation budget exceeded before a request"
                ))
            };
            let record = match result {
                Ok(reply) => json!({
                    "run":run,"fixture":"pes-history-v1","scenario":scenario.id,
                    "category":scenario.category,"variant":variant,"model":model,
                    "source_history":scenario.history,"question":scenario.query,"withdrawn":scenario.withdrawn,
                    "context_window":window,"output_reserve":1024,"temperature":0,
                    "request_hash":request_hash,"messages":recorded_messages,"answer":reply.content,
                    "reasoning":reply.reasoning_content,"tool_calls":reply.tool_calls.iter().map(|c|json!({"id":c.id,"name":c.name,"arguments":c.arguments,"raw_arguments":c.raw_arguments})).collect::<Vec<_>>(),
                    "finish_reason":reply.finish_reason,"reported_model":reply.model,
                    "usage":reply.usage.map(|u|json!({"prompt_tokens":u.prompt_tokens,"completion_tokens":u.completion_tokens,"cached_tokens":u.prompt_cached_tokens})),
                    "expected_evidence":scenario.expected,"forbidden":scenario.forbidden,
                    "elapsed_ms":started.elapsed().as_millis(),"status":"returned",
                    "human_quality_verdict":null,
                }),
                Err(_) => json!({
                    "run":run,"scenario":scenario.id,"variant":variant,"model":model,
                    "source_history":scenario.history,"question":scenario.query,"withdrawn":scenario.withdrawn,
                    "request_hash":request_hash,"messages":recorded_messages,
                    "elapsed_ms":started.elapsed().as_millis(),"status":if fits {"transport_failed"} else {"budget_exceeded"},
                    "human_quality_verdict":null,
                }),
            };
            serde_json::to_writer(&mut *report, &record)?;
            report.write_all(b"\n")?;
            report.flush()?;
            report.sync_data()?;
            anyhow::ensure!(
                record["status"] == "returned",
                "evaluation transport failed; previous artifacts retained"
            );
        }
    }
    Ok(())
}

#[test]
fn evaluation_persists_partial_output_before_stopping_on_transport_failure() {
    use std::cell::Cell;
    struct Interrupted(Cell<usize>);
    impl AiProvider for Interrupted {
        fn generate_reply_with_tools(
            &self,
            _messages: Vec<ContextMessage>,
            _tools: Option<&[crate::ai::tool::ToolSpec]>,
        ) -> anyhow::Result<crate::ai::provider::AiReply> {
            self.0.set(self.0.get() + 1);
            if self.0.get() == 2 {
                anyhow::bail!("simulated connection failure");
            }
            let mut reply = crate::ai::provider::AiReply::text("partial saved answer");
            reply.finish_reason = Some("length".into());
            reply.reasoning_content = Some("saved reasoning".into());
            Ok(reply)
        }
    }
    let fixture = Fixture::new();
    let path = fixture
        .store
        .path
        .parent()
        .unwrap()
        .join("evaluation.jsonl");
    let mut file = std::fs::File::create(&path).unwrap();
    let provider = Interrupted(Cell::new(0));
    assert!(compare(&provider, &mut file, "synthetic", Some(32768)).is_err());
    let records: Vec<serde_json::Value> = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(provider.0.get(), 2);
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["answer"], "partial saved answer");
    assert_eq!(records[0]["reasoning"], "saved reasoning");
    assert_eq!(records[0]["finish_reason"], "length");
    assert_eq!(records[1]["status"], "transport_failed");
    assert_eq!(records[0]["variant"], "current_window");
    assert_eq!(records[1]["variant"], "history_recall");
    assert!(records.iter().all(|r| r["human_quality_verdict"].is_null()));
    assert_eq!(records[0]["question"], records[1]["question"]);
    assert_ne!(records[0]["request_hash"], records[1]["request_hash"]);
}
