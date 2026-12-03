use super::*;

pub(crate) fn conversation_current(store: &Store, id: &str) -> Result<bool> {
    let Some(conversation) = store.get_conversation(id)? else {
        return Ok(false);
    };
    if conversation.archived {
        return Ok(false);
    }
    if let Some(slug) = conversation.wiki_page_slug {
        let Some(page) = store.get_wiki_page(&slug)? else {
            return Ok(false);
        };
        if page.status == "archived"
            || page.opinion.as_deref() == Some("reject")
            || crate::knowledge::dependencies::stale(store, &page.id)?
        {
            return Ok(false);
        }
    }
    if let Some(goal) = conversation.goal_id {
        let status: Option<String> = store
            .connection
            .query_row("SELECT status FROM goals WHERE id=?1", [goal], |row| {
                row.get(0)
            })
            .optional()?;
        if !status.is_some_and(|status| matches!(status.as_str(), "active" | "paused")) {
            return Ok(false);
        }
    }
    Ok(true)
}
