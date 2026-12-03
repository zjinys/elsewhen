use super::*;
use anyhow::Context;

use crate::ai::tool::result_contract::receipt;

fn tokens(model: &str, content: &str) -> usize {
    super::super::budget::text_tokens(model, &serde_json::json!(content).to_string())
}

pub(super) fn floors(registry: &ToolRegistry, calls: &[ToolCall], model: &str) -> Vec<usize> {
    calls.iter().map(|call| registry.result_contract(&call.name, model).minimum()).collect()
}

pub(super) struct BatchBudget {
    minima: std::vec::IntoIter<usize>,
    remaining: usize,
    reserved: usize,
    limit: usize,
    model: String,
}

impl BatchBudget {
    pub(super) fn for_calls(
        store: &Store,
        registry: &ToolRegistry,
        calls: &[ToolCall],
        budget: Option<(usize, String)>,
        inline_results: &[Option<&str>],
    ) -> Result<Option<Self>> {
        let Some((available, model)) = budget else {
            return Ok(None);
        };
        let mut minima = floors(registry, calls, &model);
        for (floor, result) in minima.iter_mut().zip(inline_results) {
            if let Some(content) = result {
                *floor = (*floor).max(tokens(&model, content));
            }
        }
        let limit = store
            .context_budget_settings()?
            .tool_result_limit
            .map_or(usize::MAX, |n| n as usize);
        Self::admit(available, limit, model, minima).map(Some)
    }

    pub(super) fn admit(
        remaining: usize,
        limit: usize,
        model: String,
        floors: Vec<usize>,
    ) -> Result<Self> {
        let reserved = floors.iter().sum();
        if remaining < reserved || floors.iter().any(|&floor| floor > limit) {
            return Err(super::super::budget::RequestBudgetError(format!(
                "tool_batch_budget_insufficient: batch requires {reserved} tokens, available {remaining}, individual limit {limit}; batch not executed"
            )).into());
        }
        Ok(Self {
            minima: floors.into_iter(),
            remaining,
            reserved,
            limit,
            model,
        })
    }

    pub(super) fn allocate(&mut self) -> (usize, String) {
        let calls_left = self.minima.len();
        let floor = self
            .minima
            .next()
            .expect("one allocation per admitted call");
        let spare = self.remaining - self.reserved;
        self.reserved -= floor;
        (
            (floor + spare / calls_left).min(self.limit),
            self.model.clone(),
        )
    }

    pub(super) fn charge(&mut self, content: &str, quota: usize) -> Result<()> {
        let used = tokens(&self.model, content);
        if used > quota {
            return Err(super::super::budget::RequestBudgetError(format!(
                "tool_result_budget_insufficient: result requires {used} tokens, allocated {quota}"
            ))
            .into());
        }
        self.remaining -= used;
        Ok(())
    }
}

#[test]
fn mixed_batch_reserves_each_floor_and_reuses_actual_savings() {
    let registry = ToolRegistry::default();
    let calls = ["list_rules", "synthesize_knowledge"]
        .map(|name| ToolCall::new(name, serde_json::json!({})));
    let floors = floors(&registry, &calls, "fixture");
    assert!(floors[0] < floors[1]);
    let total: usize = floors.iter().sum();
    assert!(BatchBudget::admit(total - 1, usize::MAX, "fixture".into(), floors.clone()).is_err());
    assert!(BatchBudget::admit(total, floors[1] - 1, "fixture".into(), floors.clone()).is_err());
    let mut batch =
        BatchBudget::admit(total, usize::MAX, "fixture".into(), floors.clone()).unwrap();
    let (first, _) = batch.allocate();
    assert_eq!(first, floors[0]);
    let content = "短回包";
    assert!(batch.charge(content, 0).is_err());
    batch.charge(content, first).unwrap();
    assert_eq!(batch.allocate().0, total - tokens("fixture", content));
}

#[test]
fn receipt_admission_covers_random_identifiers_for_bpe_and_heuristic_models() {
    let registry = ToolRegistry::default();
    let calls = [ToolCall::new(
        "list_events_by_date",
        serde_json::json!({"date":"2026-12-01"}),
    )];
    for model in ["gpt-4o", "deepseek-flash", "fixture"] {
        let budget = floors(&registry, &calls, model)[0];
        for _ in 0..64 {
            let id = uuid::Uuid::new_v4().to_string();
            let hash = crate::storage::knowledge::content_hash(&id);
            assert!(
                tokens(
                    model,
                    &receipt(
                        &id,
                        &hash,
                        usize::MAX,
                        "pending_approval_or_external_result"
                    )
                ) <= budget
            );
        }
    }
}

fn result_outcome(registry: &ToolRegistry, name: &str, success: bool) -> &'static str {
    if !success {
        "failed_or_unconfirmed"
    } else {
        match registry.get(name).map(|t| t.policy()) {
            Some(ToolPolicy::WriteConfirm) => "pending_approval",
            Some(ToolPolicy::WriteDirect) => "executed",
            Some(ToolPolicy::Read) => "read",
            None => "external_result",
        }
    }
}

/// Restored exchanges have their original bodies. Fit them again against the
/// actual candidate and its schema before sending its first continuation.
pub(super) fn fit_restored_results(
    store: &Store,
    conversation: &str,
    registry: &ToolRegistry,
    provider: &dyn AiProvider,
    context: &mut [ContextMessage],
    tools: Option<&[crate::ai::tool::ToolSpec]>,
) -> Result<()> {
    let mut candidates: Vec<_> = context
        .iter()
        .enumerate()
        .filter_map(|(index, message)| {
            (message.role == "tool").then_some((
                message.content.len(),
                index,
                message.exchange_id.clone()?,
            ))
        })
        .collect();
    candidates.sort_unstable_by(|a, b| b.cmp(a));
    for (_, index, id) in candidates {
        let Some(report) = provider.request_budget_report(context, tools)? else {
            break;
        };
        if report
            .input_limit
            .is_some_and(|limit| report.input_tokens_before <= limit)
        {
            break;
        }
        let exchange = store.completed_tool_exchange(conversation, &id)?;
        let original: serde_json::Value = serde_json::from_str(&exchange.content)?;
        let name = original["call"]["name"]
            .as_str()
            .context("stored tool name missing")?;
        let success = original["result"]["success"]
            .as_bool()
            .context("stored tool status missing")?;
        let compact = receipt(
            &id,
            &exchange.basis,
            exchange.content.chars().count(),
            result_outcome(registry, name, success),
        );
        if tokens(&report.model, &compact) < tokens(&report.model, &context[index].content) {
            context[index].content = compact;
        }
    }
    crate::ai::budget::validate_context_exchanges(context)
}

pub(super) fn project(
    store: &Store,
    conversation: &str,
    registry: &ToolRegistry,
    result: &ToolResultMsg,
    budget: Option<&(usize, String)>,
) -> Result<(String, Option<String>)> {
    let exchange_id = store.tool_exchange_for_result(conversation, result)?;
    let Some((available, model)) = budget else {
        return Ok((result.content.clone(), exchange_id));
    };
    if tokens(model, &result.content) <= *available {
        return Ok((result.content.clone(), exchange_id));
    }
    if let Some(id) = &exchange_id {
        let exchange = store.completed_tool_exchange(conversation, id)?;
        let outcome = result_outcome(registry, &result.call_name, result.success);
        let content = receipt(
            id,
            &exchange.basis,
            exchange.content.chars().count(),
            outcome,
        );
        if tokens(model, &content) <= *available {
            return Ok((content, exchange_id));
        }
    }
    if !result.success && exchange_id.is_none() {
        let content=serde_json::json!({"status":"unconfirmed","error":format!("{:?}",result.error_kind.unwrap_or(crate::ai::tool::ToolErrorKind::Fatal))}).to_string();
        if tokens(model, &content) <= *available {
            return Ok((content, None));
        }
    }
    Err(super::super::budget::RequestBudgetError(format!(
        "tool_result_budget_insufficient: {} result saved; required receipt cannot fit {available} tokens",
        result.call_name,
    )).into())
}

#[test]
fn every_registered_tool_and_adapter_admits_exact_floor_and_rejects_one_less() {
    let registry = ToolRegistry::eager();
    let mut names = registry.all_names();
    names.extend(["enable_tools".to_owned(), "mcp__fixture__lookup".to_owned()]);
    for name in names {
        let call = ToolCall::new(&name, serde_json::json!({}));
        let contract = registry.result_contract(&name, "gpt-4o");
        assert_eq!(contract.read_tool, "read_conversation_history");
        assert!(registry.get(contract.read_tool).is_some());
        let minimum = floors(&registry, &[call], "gpt-4o")[0];
        assert!(minimum >= contract.minimum_error && minimum >= contract.minimum_receipt);
        let mut batch =
            BatchBudget::admit(minimum, minimum, "gpt-4o".into(), vec![minimum]).unwrap();
        assert_eq!(batch.allocate().0, minimum);
        assert!(
            BatchBudget::admit(minimum - 1, minimum, "gpt-4o".into(), vec![minimum]).is_err(),
            "{name}"
        );
    }
}
