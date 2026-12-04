//! system 上下文组装：基础设定、背景记忆与内容对话提示。

use super::prompts::TOOL_GUIDES;
use super::*;

/// Stable instructions and live application state have separate provenance and budgets.
pub(crate) fn build_system_context(
    store: &Store,
    conversation_id: &str,
) -> Result<Vec<ContextMessage>> {
    let resources = store.prompt_for_run("chat.context.fixed_contract")?;
    let strings = crate::storage::prompts::render::TextResources::parse(&resources)?;
    let mut context = vec![
        ContextMessage::new(
            "system",
            format!(
                "{}\n{}\n{}",
                store.prompt_for_run("chat.personal.policy")?,
                store.prompt_for_run("chat.fixed_contract")?,
                store.output_language_directive(true)?
            ),
        )
        .with_segment(
            SegmentPurpose::StableSetup,
            SegmentOrigin::Application,
            Some("elsewhen-chat-setup-v1"),
            OmissionPolicy::Required,
        ),
    ];
    // R2B：按需工具指南——常驻（非延迟）工具的详细句式渲染为独立 system
    // message（只追加、不并入基底，保住 base 消息的前缀稳定性）；延迟工具
    // 的用法由 schema description 承担，激活前不占上下文。
    let resident = crate::ai::tool::ToolRegistry::deferred_runtime().resident_tool_names();
    let mut guide_text = String::new();
    for (label, tools, _) in TOOL_GUIDES {
        if tools.iter().any(|t| resident.contains(*t)) {
            guide_text.push_str(strings.literal(&format!("guide_{label}"))?);
            guide_text.push_str("\n\n");
        }
    }
    if !guide_text.is_empty() {
        context.push(
            ContextMessage::new("system", guide_text.trim_end().to_string()).with_segment(
                SegmentPurpose::StableSetup,
                SegmentOrigin::Application,
                Some("elsewhen-chat-tool-guides-v1"),
                OmissionPolicy::Required,
            ),
        );
    }
    let mut prompt = String::new();
    let mut is_knowledge_mentor = false;
    let mut is_studio = false;
    let mut goal_chat = None;
    if let Some(conversation) = store.get_conversation(conversation_id)? {
        is_knowledge_mentor = conversation.assistant_mode == "knowledge_mentor"
            || conversation.wiki_page_slug.is_some();
        if is_knowledge_mentor {
            prompt.push_str(strings.literal("knowledge_mentor")?);
        }
        // 目标专属讨论会话（goal_mentor）：AI 是这条目标的幕僚与镜子。
        // 上下文即该目标的全部目标背景；所有变更（暂停/达成/复活/改行动）
        // 都通过确认制工具提议，绝不直接声称已修改。
        if conversation.assistant_mode == "goal_mentor" {
            if let Some(goal_id) = &conversation.goal_id {
                if let Some(goal) = store.get_goal(goal_id)? {
                    goal_chat = Some(goal.id.clone());
                    prompt.push_str(&strings.render(
                        "goal_mentor",
                        &[
                            ("goal", crate::knowledge::shorten(&goal.content, 360)),
                            ("phase", strings.literal(goal.phase.as_str())?.to_string()),
                        ],
                    )?);
                    prompt.push_str(&format!(
                        "\n[goal_id={} revision={} content_range=0..{}/{} read_tool=list_goals]",
                        goal.id,
                        goal.updated_at,
                        goal.content.chars().count().min(360),
                        goal.content.chars().count()
                    ));
                    if let Some(why) = &goal.why {
                        prompt.push_str(
                            &strings
                                .render("why", &[("value", crate::knowledge::shorten(why, 240))])?,
                        );
                    }
                    if let Some(focus) = &goal.current_focus {
                        prompt.push_str(&strings.render(
                            "focus",
                            &[("value", crate::knowledge::shorten(focus, 240))],
                        )?);
                    }
                    if let Some(blocker) = &goal.blocker {
                        prompt.push_str(&strings.render(
                            "blocker",
                            &[("value", crate::knowledge::shorten(blocker, 240))],
                        )?);
                    }
                    if let Some(done) = &goal.done_criteria {
                        prompt.push_str(
                            &strings.render(
                                "done",
                                &[("value", crate::knowledge::shorten(done, 240))],
                            )?,
                        );
                    }
                    // 同计划前序承接：步骤推进时实质讨论常在前一步的会话里，
                    // 不注入则新步骤的幕僚「从零开始」失忆。只注入有界尾部
                    // （8 条、每条截到 160 字）并标注来源；不搬移历史消息，
                    // 原文仍留在前序目标的专属会话里（单一来源不变）。
                    if let Some(predecessor) = store.goal_chat_predecessor(goal_id)? {
                        prompt.push_str(&strings.render(
                            "goal_predecessor",
                            &[
                                (
                                    "goal",
                                    crate::knowledge::shorten(&predecessor.goal_content, 240),
                                ),
                                ("count", predecessor.message_count.to_string()),
                            ],
                        )?);
                        for (role, content) in &predecessor.tail {
                            let key = if role == "user" {
                                "goal_predecessor_user"
                            } else {
                                "goal_predecessor_assistant"
                            };
                            prompt.push_str(&strings.render(key, &[("value", content.clone())])?);
                        }
                    }
                }
            }
        }
        // 目标工作室：goal_mentor 且目标尚不存在的空闲会话（可能带保留 id
        // `goal-studio`，也可能已是认领前的普通工作室会话）。AI 是拆解幕僯；
        // create_plan / create_goal 确认后由 bind_goal_chat_conversation
        // 认领，下方 goal 分支自动接管，同一会话变身目标专属讨论。
        if conversation.assistant_mode == "goal_mentor"
            && conversation
                .goal_id
                .as_ref()
                .map_or(true, |gid| store.get_goal(gid).ok().flatten().is_none())
        {
            is_studio = true;
            prompt.push_str(strings.literal("studio")?);
        }
        let title = conversation
            .title
            .as_deref()
            .unwrap_or(strings.literal("untitled")?);
        prompt.push_str(strings.literal("conversation")?);
        prompt.push_str(&crate::knowledge::shorten(title, 160));
        if let Some(tag) = &conversation.tag {
            prompt.push_str(strings.literal("tag")?);
            prompt.push_str(tag);
            prompt.push_str(strings.literal("tag_end")?);
        }
    }
    let input_already_recorded = store
        .latest_event_id_for_conversation(conversation_id)?
        .is_some();
    // 目标专属讨论与立项工作室同样不记事件（属于目标域，不属于原始记录流）。
    let is_goal_mentor = goal_chat.is_some() || is_studio;
    if is_goal_mentor {
        if let Some(profile) = personal_profile_context(store, conversation_id)? {
            context.push(profile);
        }
        prompt.push_str(strings.literal("auto_references")?);
        let (profile, _) = store.planning_profile()?;
        let missing = [
            (
                strings.literal("skills_missing")?,
                profile.skills.trim().is_empty(),
            ),
            (
                strings.literal("resources_missing")?,
                profile.resources.trim().is_empty(),
            ),
            (
                strings.literal("limits_missing")?,
                profile.limits.trim().is_empty(),
            ),
            (
                strings.literal("preferences_missing")?,
                profile.preferences.trim().is_empty(),
            ),
        ]
        .into_iter()
        .filter_map(|(name, missing)| missing.then_some(name))
        .collect::<Vec<_>>();
        prompt.push_str(strings.literal("profile_check")?);
        if missing.len() == 4 {
            prompt.push_str(strings.literal("profile_empty")?);
        } else if !missing.is_empty() {
            prompt.push_str(&strings.render(
                "missing",
                &[(
                    "value",
                    (missing.join(strings.literal("separator")?)).to_string(),
                )],
            )?);
        }
        prompt.push_str(strings.literal("profile_sufficiency")?);
    }

    if let Some(goal_id) = &goal_chat {
        if let Ok((references, _)) = store.goal_references(goal_id) {
            if !references.is_empty() {
                prompt.push_str(strings.literal("references")?);
            }
            for reference in references.into_iter().take(3) {
                prompt.push_str(&strings.render(
                    "reference",
                    &[
                        ("slug", reference.slug),
                        ("title", crate::knowledge::shorten(&reference.title, 120)),
                        (
                            "summary",
                            crate::knowledge::shorten(&reference.summary, 240),
                        ),
                    ],
                )?);
            }
        }
        if let Ok(workspace) = store.get_goal_workspace(goal_id) {
            if !workspace.checklist.is_empty() || !workspace.deliverables.is_empty() {
                let done_count = workspace.checklist.iter().filter(|item| item.done).count();
                prompt.push_str(&format!(
                    "\n[goal_workspace checklist={}/{} deliverables={}]",
                    done_count,
                    workspace.checklist.len(),
                    workspace.deliverables.len()
                ));
                for item in workspace.checklist.iter().take(12) {
                    let mark = if item.done { "x" } else { " " };
                    prompt.push_str(&format!(
                        "\n- [{mark}] {}",
                        crate::knowledge::shorten(&item.text, 100)
                    ));
                }
                for deliverable in workspace.deliverables.iter().take(6) {
                    prompt.push_str(&format!(
                        "\n- [draft:{}] {}",
                        crate::knowledge::shorten(&deliverable.title, 60),
                        crate::knowledge::shorten(&deliverable.content.replace('\n', " "), 120)
                    ));
                }
            }
        }
    }

    let allow_record_event = !is_knowledge_mentor && !is_goal_mentor && !input_already_recorded;
    if input_already_recorded {
        prompt.push_str(strings.literal("already_recorded")?);
    } else if allow_record_event {
        prompt.push_str(strings.literal("recording_discipline")?);
    }
    context.push(
        ContextMessage::new("system", std::mem::take(&mut prompt)).with_segment(
            SegmentPurpose::ConversationState,
            SegmentOrigin::Conversation,
            Some(conversation_id),
            OmissionPolicy::Required,
        ),
    );
    // 注入活跃目标（FR-PES-005-02 / G2 目标背景与航向对照）。
    //
    // 与个人规则库同属「用户自述的长期上下文」，但用法不同：规则是行为约束，
    // 要逐条对照检查；目标是用户一切活动的航向基准（主动对照，不是被动的背景板）。
    // 涉及取舍、规划、知识沉淀方向时默认对照当前行动；但日常闲聊与独立具体
    // 问题保持零打扰，不生硬把话题往目标上拽。
    // A pending semantic card is optional background, not a new task. Legacy
    // pinned bundles predate this resource and retain their original behavior.
    if !is_knowledge_mentor {
        if let Ok(intro) = strings.literal("compass_context") {
            if let Some(nudge) = store.get_active_compass_nudge()? {
                if let Some((_, output, _)) = store.compass_details(&nudge.id)? {
                    prompt.push_str(intro);
                    prompt.push_str(&serde_json::json!({"goal_id":nudge.goal_id,"assessment":serde_json::from_str::<serde_json::Value>(&output)?}).to_string());
                }
            }
        }
    }
    let active_goals = store.list_active_goals()?;
    if active_goals.is_empty() {
        prompt.push_str(strings.literal("no_goals")?);
    } else {
        prompt.push_str(strings.literal("active_goals")?);
        let mut truncated = false;
        let mut preview = |text: &str| {
            let mut chars = text.chars();
            let mut snippet: String = chars.by_ref().take(120).collect();
            if chars.next().is_some() {
                truncated = true;
                snippet.push('…');
            }
            snippet
        };
        for goal in &active_goals {
            prompt.push_str(&strings.render(
                "active_goal",
                &[
                    ("phase", strings.literal(goal.phase.as_str())?.to_string()),
                    ("id", (goal.id).to_string()),
                    ("goal", preview(&goal.content)),
                ],
            )?);
            if let Some(why) = &goal.why {
                if !why.trim().is_empty() {
                    prompt.push_str(
                        &strings.render("active_why", &[("value", preview(why.trim()))])?,
                    );
                }
            }
            if let Some(focus) = &goal.current_focus {
                if !focus.trim().is_empty() {
                    prompt.push_str(
                        &strings.render("active_focus", &[("value", preview(focus.trim()))])?,
                    );
                }
            }
            if let Some(blocker) = &goal.blocker {
                if !blocker.trim().is_empty() {
                    prompt.push_str(
                        &strings.render("active_blocker", &[("value", preview(blocker.trim()))])?,
                    );
                }
            }
            if let Some(done) = &goal.done_criteria {
                if !done.trim().is_empty() {
                    prompt.push_str(
                        &strings.render("active_done", &[("value", preview(done.trim()))])?,
                    );
                }
            }
        }
        if truncated {
            prompt.push_str("\n… → enable_tools → list_goals\n");
        }
    }

    context.push(
        ContextMessage::new("system", std::mem::take(&mut prompt)).with_segment(
            SegmentPurpose::Goals,
            SegmentOrigin::Goals,
            Some("active-goals"),
            OmissionPolicy::Required,
        ),
    );
    // 规则库与主对话解耦（瘦身）：不再全量注入规则文本——规则库会持续增长，
    // 全量注入会让基座随规则数线性膨胀。常驻只播报规模与查询方式；全文按
    // 需经常驻 list_rules 工具获取（模型在触发场景自主查询）。
    let rule_count = store.count_active_rules()?;
    let rules_note = if rule_count == 0 {
        strings.literal("rules_empty")?.to_string()
    } else {
        strings.render(
            "rules",
            &[("count", rule_count.to_string()), ("tags", String::new())],
        )?
    };
    prompt.push_str(&rules_note);
    context.push(ContextMessage::new("system", prompt).with_segment(
        SegmentPurpose::PersonalRules,
        SegmentOrigin::Rules,
        Some("active-personal-rules"),
        OmissionPolicy::Required,
    ));
    Ok(context)
}

pub(crate) fn personal_profile_context(
    store: &Store,
    conversation_id: &str,
) -> Result<Option<ContextMessage>> {
    if store
        .get_conversation(conversation_id)?
        .is_some_and(|c| c.assistant_mode == "knowledge_mentor" || c.wiki_page_slug.is_some())
    {
        return Ok(None);
    }
    let resources = store.prompt_for_run("chat.context.fixed_contract")?;
    let strings = crate::storage::prompts::render::TextResources::parse(&resources)?;
    let mut text = strings.literal("profile_facts")?.to_owned();
    // An invalid/withdrawn profile contributes no cached facts. Keep the
    // discipline available so explicit corrections can use the existing tool.
    if let Ok((profile, _)) = store.planning_profile() {
        for (key, value) in [
            ("skills", profile.skills),
            ("resources", profile.resources),
            ("limits", profile.limits),
            ("preferences_missing", profile.preferences),
        ] {
            if !value.trim().is_empty() {
                text.push_str(&strings.render(
                    "profile_field",
                    &[
                        ("label", strings.literal(key)?.into()),
                        ("value", value.chars().take(500).collect()),
                    ],
                )?);
                text.push_str(&format!(
                    "\n[profile/me field={key} content_hash={} range=0..{}/{} read_tool=get_wiki_page]\n",
                    crate::storage::knowledge::content_hash(&value),
                    value.chars().count().min(500), value.chars().count()
                ));
            }
        }
    }
    text.push_str(strings.literal("profile_discipline")?);
    Ok(Some(ContextMessage::new("system", text).with_segment(
        SegmentPurpose::PersonalProfile,
        SegmentOrigin::KnowledgePage,
        Some("profile/me"),
        OmissionPolicy::Required,
    )))
}

/// 今日记忆真检索（决策辅助 D6，合并今日记忆提案）：把今天记录下来的
/// 事件原文作为可选背景注入,让 AI 回答「今天记了什么」时是在真检索,
/// 不是靠模型推断编造。红线：只呈现原文快照,不评价不汇总;没有记录时
/// 不注入（AI 无素材,由基础角色的零编造约束兜底,不为此每次多花一段）。
/// knowledge_mentor / 知识库页对话模式跳过（与 recent_background 同口径）。
pub(crate) fn today_memory_background(
    store: &Store,
    conversation_id: &str,
) -> Result<Option<ContextMessage>> {
    let resources = store.prompt_for_run("chat.context.fixed_contract")?;
    let strings = crate::storage::prompts::render::TextResources::parse(&resources)?;
    let is_knowledge_mentor = store.get_conversation(conversation_id)?.is_some_and(|c| {
        c.assistant_mode == "knowledge_mentor"
            || c.wiki_page_slug.is_some()
            || c.assistant_mode == "goal_mentor"
    });
    if is_knowledge_mentor {
        return Ok(None);
    }
    let today = chrono::Local::now().date_naive();
    let mut entries: Vec<(String, String, String)> = store
        .daily_entries(today)?
        .into_iter()
        .filter(|entry| {
            store.recordable_event(&entry.event_id).unwrap_or(false)
                && store.memory_event_visible(&entry.event_id).unwrap_or(false)
                && !store
                    .memory_source_suppressed("event", &entry.event_id)
                    .unwrap_or(true)
        })
        .map(|entry| (entry.event_id, entry.recorded_at, entry.raw_text))
        .collect();
    if entries.is_empty() {
        return Ok(None);
    }
    // 记录时间正序呈现（今天一整天的时间线）。
    entries.reverse();
    let mut prompt = String::from(strings.literal("personal_today")?);
    let mut count = 0;
    for (event_id, recorded_at, raw_text) in entries {
        let time = chrono::DateTime::parse_from_rfc3339(&recorded_at)
            .map(|dt| dt.with_timezone(&chrono::Local).format("%H:%M").to_string())
            .unwrap_or_else(|_| String::new());
        let text: String = raw_text.chars().take(160).collect();
        prompt.push_str(&format!(
            "- {time} {text} [event_id={event_id} content_hash={} range=0..{}/{}]\n",
            crate::storage::knowledge::content_hash(&raw_text),
            raw_text.chars().count().min(160), raw_text.chars().count()
        ));
        count += 1;
        if count >= 12 {
            break;
        }
    }
    let message = ContextMessage::new("system", prompt).with_segment(
        SegmentPurpose::CrossConversation,
        SegmentOrigin::StoredMessage,
        Some("today-recorded-events"),
        OmissionPolicy::OptionalBackground,
    );
    Ok(Some(message))
}
