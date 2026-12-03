use super::*;

pub(crate) fn project_predicate(value: &str) -> bool {
    matches!(value, "project_open" | "project_closed" | "project_format")
}

pub(crate) fn private_text(text: &str) -> bool {
    let compact = text.to_ascii_lowercase().replace([' ', '_', '-'], "");
    crate::local_sources::sanitize_evidence(text).contains("[敏感配置已省略]")
        || [
            "clientid",
            "clientsecret",
            "accountid",
            "userid",
            "apikey",
            "accesstoken",
            "password",
            "bearer",
            "privatekey",
            "密钥",
            "密码",
            "账号",
            "帐号",
            "手机号",
            "电话号码",
            "邮箱",
            "{{secret:",
            "sklive",
            "ghp_",
        ]
        .iter()
        .any(|marker| compact.contains(marker))
        || text
            .split(|character: char| !character.is_ascii_digit())
            .any(|digits| (10..=16).contains(&digits.len()))
        || text
            .split_whitespace()
            .any(|word| word.contains('@') && word.contains('.'))
}

impl Store {
    pub(super) fn memory_project_current(&self, claim: &Claim) -> Result<bool> {
        if !project_predicate(&claim.predicate) {
            return Ok(true);
        }
        let latest: Option<String> = self.connection.query_row(
            "SELECT p.id FROM personal_memory_claims p
             LEFT JOIN messages m ON m.id=(SELECT json_extract(b.value,'$.id') FROM json_each(p.basis_json) b JOIN messages source ON source.id=json_extract(b.value,'$.id') ORDER BY source.rowid DESC LIMIT 1)
             JOIN conversations c ON c.id=p.conversation_id
             WHERE p.subject=?1 AND p.predicate IN ('project_open','project_closed','project_format')
             AND (p.predicate='project_format')=(?2='project_format')
             AND (p.conversation_id=?3 OR (c.archived=0 AND c.goal_id IS NULL AND c.wiki_page_slug IS NULL AND EXISTS(SELECT 1 FROM conversations owner WHERE owner.id=?3 AND owner.goal_id IS NULL AND owner.wiki_page_slug IS NULL)))
             ORDER BY julianday(m.created_at) DESC,m.rowid DESC,p.rowid DESC LIMIT 1",
            params![claim.subject,claim.predicate,claim.conversation_id], |row|row.get(0)).optional()?;
        Ok(latest.as_deref() == Some(&claim.id))
    }

}
