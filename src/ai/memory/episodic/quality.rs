//! Opt-in paid evaluation. Every response is flushed before the next call.
use super::*;
use crate::ai::{
    memory::ContextMessage,
    provider::{AiProvider, AiReply, OpenAiCompatibleConfig, OpenAiCompatibleProvider},
    tool::{ToolRegistry, ToolSpec},
};
use std::{
    cell::{Cell, RefCell},
    io::Write,
};

struct Recorder<'a> {
    provider: &'a dyn AiProvider,
    output: RefCell<&'a mut std::fs::File>,
    scenario: String,
    mode: String,
    remaining: Cell<usize>,
    model: String,
}
impl AiProvider for Recorder<'_> {
    fn generate_reply_with_tools(
        &self,
        messages: Vec<ContextMessage>,
        tools: Option<&[ToolSpec]>,
    ) -> Result<AiReply> {
        let wire = json!({"messages":messages.iter().map(|m|json!({"role":m.role,"content":m.content,"tool_calls":m.tool_calls.as_ref().map(|calls|calls.iter().map(|c|json!({"name":c.name,"arguments":c.arguments})).collect::<Vec<_>>())})).collect::<Vec<_>>(),"tools":tools});
        let estimate = crate::ai::budget::text_tokens(&self.model, &wire.to_string()) + 1024;
        ensure!(
            estimate <= self.remaining.get(),
            "evaluation_total_budget_exhausted"
        );
        let started = std::time::Instant::now();
        let response = self.provider.generate_reply_with_tools(messages, tools)?;
        let charged = response
            .usage
            .as_ref()
            .map(|u| u.total_tokens as usize)
            .unwrap_or(estimate);
        self.remaining
            .set(self.remaining.get().saturating_sub(charged));
        let usage=response.usage.as_ref().map(|u|json!({"prompt":u.prompt_tokens,"completion":u.completion_tokens,"total":u.total_tokens}));
        let row = json!({"scenario":self.scenario,"mode":self.mode,"remaining_total_tokens":self.remaining.get(),"unknown_usage_charged_estimate":response.usage.is_none(),"elapsed_ms":started.elapsed().as_millis() as u64,"content":response.content,"reasoning":response.reasoning_content,"usage":usage,"tools":response.tool_calls.iter().map(|c|json!({"name":c.name,"arguments":c.arguments})).collect::<Vec<_>>()});
        let mut output = self.output.borrow_mut();
        writeln!(output, "{row}")?;
        output.flush()?;
        Ok(response)
    }
    fn fits_request(&self, messages: &[ContextMessage]) -> Result<bool> {
        self.provider.fits_request(messages)
    }
    fn input_headroom(
        &self,
        messages: &[ContextMessage],
        tools: Option<&[ToolSpec]>,
    ) -> Result<Option<(usize, String)>> {
        self.provider.input_headroom(messages, tools)
    }
}

#[test]
#[ignore = "explicit live channel config and durable ELSEWHEN_EPISODIC_EVAL_OUTPUT required"]
fn episodic_real_model_comparison() {
    let output =
        std::env::var_os("ELSEWHEN_EPISODIC_EVAL_OUTPUT").expect("persistent output path required");
    let mut output = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(output)
        .unwrap();
    let mut config: OpenAiCompatibleConfig = serde_json::from_str(
        &std::env::var("ELSEWHEN_ACCEPTANCE_PROVIDER_JSON")
            .expect("explicit channel config required"),
    )
    .unwrap();
    config.context_window = Some(32768);
    config.temperature = 0.0;
    let model = config.model.clone();
    let provider = OpenAiCompatibleProvider::new(config)
        .unwrap()
        .with_output_reserve(1024);
    let scenarios: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../docs/testing/fixtures/episodic-recall-v1.json"
    ))
    .unwrap();
    for scenario in scenarios {
        for mode in ["baseline", "tools", "tools_and_directory"] {
            let f = super::tests::Fixture::new();
            let mut input = None;
            for turn in scenario["history"].as_array().unwrap() {
                let role = turn[0].as_str().unwrap();
                let id = f.send(role, turn[1].as_str().unwrap(), None);
                if role == "user" {
                    input = Some(id);
                } else if let Some(input) = &input {
                    f.store
                        .connection
                        .execute(
                            "INSERT OR IGNORE INTO message_response_links VALUES(?1,?2)",
                            params![id, input],
                        )
                        .unwrap();
                }
            }
            f.index();
            let recorder = Recorder {
                provider: &provider,
                output: RefCell::new(&mut output),
                scenario: scenario["id"].as_str().unwrap().into(),
                mode: mode.into(),
                remaining: Cell::new(32_768),
                model: model.clone(),
            };
            if mode == "tools_and_directory" {
                for _ in 0..scenario["history"].as_array().unwrap().len().min(12) {
                    let _ = directory::run(&f.store, &recorder);
                }
            }
            let query = scenario["query"].as_str().unwrap();
            f.store
                .send_message(&f.target, "user", query, None)
                .unwrap();
            let mut context = vec![
                ContextMessage::new(
                    "system",
                    "Use available history only when relevant. Attribute evidence precisely. No evidence means unknown, not agreement.",
                ),
                ContextMessage::new("user", query),
            ];
            let result = if mode == "baseline" {
                // Frozen previous cross-session baseline: recent user-only excerpts.
                let recent = scenario["history"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|t| t[0] == "user")
                    .rev()
                    .take(6)
                    .map(|t| t[1].as_str().unwrap().chars().take(160).collect::<String>())
                    .collect::<Vec<_>>();
                context.insert(
                    1,
                    ContextMessage::new("system", json!({"recent_user_only":recent}).to_string()),
                );
                recorder
                    .generate_reply_with_tools(context, None)
                    .map(|r| r.content)
            } else {
                crate::ai::conversation::run_agent_loop(
                    &recorder,
                    "evaluation",
                    &mut context,
                    &ToolRegistry::default(),
                    &f.store,
                    &f.target,
                    chrono::Utc::now(),
                )
                .map(|r| r.content)
            };
            let row = json!({"scenario":scenario["id"],"mode":mode,"result":result.as_ref().ok(),"error":result.as_ref().err().map(ToString::to_string),"rubric":scenario["rubric"],"window":32768,"output_reserve":1024,"total_token_allowance_including_directory":32768,"quality_judgment":"pending_human_review"});
            drop(recorder);
            writeln!(output, "{row}").unwrap();
            output.flush().unwrap();
        }
    }
}
