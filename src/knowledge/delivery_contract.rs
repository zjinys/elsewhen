use super::*;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Contract {
    pub spec: String,
    pub task_id: String,
    pub request_message_id: String,
    pub conversation_id: String,
    pub original_question: String,
    pub deliverable: String,
    pub reading_mode: String,
    pub scope: String,
    pub requirements: Vec<(String, String)>,
    pub output_language: String,
    pub language_directive: String,
    pub prompt_bundle_id: String,
    pub instruction_basis: String,
}

impl Contract {
    pub(crate) fn create(
        store: &Store,
        task_id: &str,
        request_message_id: &str,
        conversation: &str,
        question: &str,
        mode: &str,
        bundle: &str,
    ) -> Result<Self> {
        let lower = question.to_lowercase();
        let deliverable = if ["比较", "对比", "区别", "compare", "comparison", "versus"]
            .iter()
            .any(|word| lower.contains(word))
        {
            "comparison"
        } else if [
            "教程",
            "指南",
            "怎么做",
            "如何",
            "步骤",
            "how to",
            "guide",
            "tutorial",
        ]
        .iter()
        .any(|word| lower.contains(word))
        {
            "guide"
        } else {
            "explanation"
        };
        Ok(Self {
            spec: "background-delivery-v1".into(),
            task_id: task_id.into(),
            request_message_id: request_message_id.into(),
            conversation_id: conversation.into(),
            original_question: question.into(),
            deliverable: deliverable.into(),
            reading_mode: mode.into(),
            scope: "selected local knowledge; existing explicit-read authorization only".into(),
            requirements: vec![
                ("request".into(), question.into()),
                ("evidence".into(), "Preserve source scope, conditions, disagreements and provenance; disclose missing evidence without invention.".into()),
                ("deliverable".into(), store.render_processing_instruction(
                    &format!("background_{deliverable}"), &[])?),
            ],
            output_language: store.run_language()?.response.locale,
            language_directive: store.output_language_directive(false)?,
            prompt_bundle_id: bundle.into(),
            instruction_basis: store.prompt_dependency(&[
                "task.processing.fixed_contract", "chat.execution.fixed_contract",
                "knowledge.processing.fixed_contract", "summary.policy", "summary.fixed_contract",
            ])?,
        })
    }

    pub(crate) fn hash(&self) -> Result<String> {
        Ok(content_hash(&serde_json::to_string(self)?))
    }
}

pub(crate) fn from_state(store: &Store, state: &serde_json::Value) -> Result<Option<Contract>> {
    let request = state["request_message_id"].as_str();
    let background: Option<(String, String, String)> = store.connection.query_row(
        "SELECT id,conversation_id,question FROM chat_background_tasks WHERE trigger_message_id=?1",
        params![request], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    ).optional()?;
    if background.is_none() && state.get("delivery_contract").is_none() {
        return Ok(None);
    }
    let contract: Contract = serde_json::from_value(state["delivery_contract"].clone())
        .context("background_delivery_contract_missing")?;
    let (id, conversation, question) = background.context("background_delivery_task_missing")?;
    anyhow::ensure!(
        contract.spec == "background-delivery-v1"
            && contract.task_id == id
            && contract.request_message_id == request.unwrap_or("")
            && contract.conversation_id == conversation
            && state["conversation_id"] == conversation
            && contract.original_question == question
            && store
                .message_content(&contract.request_message_id)?
                .as_deref()
                == Some(question.as_str())
            && state["original_question"] == question
            && state["mode"] == contract.reading_mode
            && state["contract_hash"] == contract.hash()?,
        "background_delivery_contract_mismatch"
    );
    let active = super::background_query::request_message(store)?;
    anyhow::ensure!(
        active
            .as_deref()
            .is_none_or(|value| value == contract.request_message_id),
        "background_delivery_request_mismatch"
    );
    let owner: String = store.connection.query_row(
        "SELECT owner_id FROM prompt_bundles WHERE id=?1 AND owner_kind='background_task'",
        [&contract.prompt_bundle_id],
        |row| row.get(0),
    )?;
    anyhow::ensure!(
        owner.starts_with(&format!("query:{}:", contract.task_id)),
        "background_delivery_bundle_mismatch"
    );
    let _scope = store.use_prompt_bundle(&contract.prompt_bundle_id);
    let frozen = Contract::create(
        store,
        &id,
        request.unwrap_or(""),
        &conversation,
        &question,
        crate::ai::conversation::requested_knowledge_reading_mode(&question),
        &contract.prompt_bundle_id,
    )?;
    anyhow::ensure!(frozen == contract, "background_delivery_contract_mismatch");
    Ok(Some(contract))
}

pub(crate) fn validate_review(store: &Store, state: &serde_json::Value) -> Result<()> {
    if let Some(contract) = from_state(store, state)? {
        anyhow::ensure!(
            state["answer_review"]["contract_hash"] == contract.hash()?
                && state["answer_review"]["spec"] == super::answer_check::spec(),
            "background_delivery_review_mismatch"
        );
    }
    Ok(())
}
