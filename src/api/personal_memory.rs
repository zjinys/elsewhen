use crate::storage::Store;
use anyhow::Result;

fn store() -> Result<Store> {
    Store::open(&crate::config::AppConfig::load()?.database_path)
}

pub fn get_personal_memory() -> Result<String> {
    let document = store()?.narrative_visible()?;
    Ok(serde_json::json!({"revision":document.revision,"updated_at":document.updated_at,"text":document.text(),"paragraphs":document.paragraphs,"forgotten":document.forgotten.iter().map(|paragraph| serde_json::json!({"id":paragraph.id,"text":paragraph.text})).collect::<Vec<_>>()} ).to_string())
}

pub fn edit_personal_memory(expected_revision: String, content: String) -> Result<()> {
    store()?.edit_narrative(&expected_revision, &content)?;
    Ok(())
}

pub fn forget_personal_memory(expected_revision: String, paragraph_id: String) -> Result<()> {
    store()?.forget_narrative(&expected_revision, &paragraph_id)?;
    Ok(())
}

pub fn restore_personal_memory(expected_revision: String, paragraph_id: String) -> Result<()> {
    store()?.restore_narrative(&expected_revision, &paragraph_id)?;
    Ok(())
}

pub fn get_message_memory_usage(conversation_id: String, message_id: String) -> Result<String> {
    Ok(store()?
        .memory_usage_for_message(&conversation_id, &message_id)?
        .to_string())
}
