#[allow(unused_imports)]
use super::*;

#[test]
fn compress_context_never_truncates_primary_prompt_even_if_over_budget() {
    let primary = "核心指令".repeat(100);
    let mut context = vec![
        ContextMessage::new("system", primary.clone()),
        ContextMessage::new("user", "当前问题"),
    ];

    compress_context(&mut context, 10);

    assert_eq!(context[0].content, primary);
    assert_eq!(context.last().unwrap().content, "当前问题");
}

#[test]
fn compress_context_does_nothing_when_within_budget() {
    let mut context = vec![ContextMessage::new("user", "短消息")];
    let before = context.clone();
    compress_context(&mut context, 40);
    assert_eq!(context.len(), before.len());
    assert_eq!(context[0].content, before[0].content);
}

#[test]
fn system_prompt_states_no_goals_when_empty() {
    let (store, conversation_id, path) = setup_store();
    let prompt = system_prompt_of(&store, &conversation_id);
    assert!(
        prompt.contains("尚未设定任何活跃目标") || prompt.contains("尚未设定任何目标"),
        "空态应明说无目标，不静默省略：\n{prompt}"
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn system_prompt_no_longer_carries_rule_corpus() {
    let (store, conversation_id, path) = setup_store();
    let rule_text = "和大型企业的人沟通重要事项必须留痕";
    store
        .add_rule_with_essence(
            rule_text,
            crate::storage::RuleStatus::Active,
            None,
            Some("独有语义标签"),
        )
        .unwrap();
    let prompt = system_prompt_of(&store, &conversation_id);
    // 规则库解耦瘦身：基座只播报规模与查询入口，规则原文不随对话注入
    // （全文按需经 list_rules 工具获取），stable_setup 不随规则数膨胀。
    assert!(
        prompt.contains("个人规则库现有 1 条生效规则"),
        "实际:\n{prompt}"
    );
    assert!(!prompt.contains("独有语义标签"));
    assert!(prompt.contains("list_rules"), "应指名查询工具");
    assert!(
        !prompt.contains(rule_text),
        "规则原文不应再进基座，实际:\n{prompt}"
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn system_prompt_injects_active_goals_with_phase_labels() {
    use crate::storage::GoalPhase;
    let (store, conversation_id, path) = setup_store();
    store
        .create_goal("三个月内发 1.0", GoalPhase::Near)
        .unwrap();
    store
        .create_goal("三年内决策有据", GoalPhase::Long)
        .unwrap();

    let prompt = system_prompt_of(&store, &conversation_id);
    assert!(
        prompt.contains("[近期][ID:") && prompt.contains("三个月内发 1.0"),
        "实际:\n{prompt}"
    );
    assert!(
        prompt.contains("[长远][ID:") && prompt.contains("三年内决策有据"),
        "实际:\n{prompt}"
    );
    let _ = std::fs::remove_file(path);
}

/// 目标段必须带反向护栏：防烦防说教，不强拉目标。
#[test]
fn goal_block_carries_guards_against_nagging() {
    use crate::storage::GoalPhase;
    let (store, conversation_id, path) = setup_store();
    store.create_goal("上线 v1", GoalPhase::Near).unwrap();
    let prompt = system_prompt_of(&store, &conversation_id);
    assert!(
        prompt.contains("不生硬说教或强行把话题往目标上拽"),
        "缺少不强行拉扯目标的护栏：\n{prompt}"
    );
    let _ = std::fs::remove_file(path);
}

/// AI 侧定位升级（2026-11-02 review）：目标是「航向基准·主动对照」，
/// 不再是「战略背景」；准则带工具启用时机与审阅确认纪律。
#[test]
fn goal_block_states_navigation_baseline_and_tool_timing() {
    use crate::storage::GoalPhase;
    let (store, conversation_id, path) = setup_store();
    store.create_goal("上线 v1", GoalPhase::Near).unwrap();
    let prompt = system_prompt_of(&store, &conversation_id);
    assert!(
        prompt.contains("航向基准"),
        "段头应声明航向基准定位：\n{prompt}"
    );
    assert!(
        prompt.contains("默认对照"),
        "准则应含主动对照语义：\n{prompt}"
    );
    assert!(
        !prompt.contains("战略背景"),
        "旧「战略背景」被动定位应退场：\n{prompt}"
    );
    assert!(
        prompt.contains("goal-management"),
        "应带技能包启用时机：\n{prompt}"
    );
    assert!(
        prompt.contains("list_goals")
            && prompt.contains("update_goal_facets")
            && prompt.contains("create_goal"),
        "应点名核心目标工具：\n{prompt}"
    );
    let _ = std::fs::remove_file(path);
}

/// 目标目标背景（why, focus, blocker, done）正确注入到航向基准段中。
#[test]
fn goal_block_injects_cognitive_facets() {
    use crate::storage::GoalPhase;
    let (store, conversation_id, path) = setup_store();
    store
        .create_goal_with_facets(
            "跑通多端同步",
            GoalPhase::Near,
            Some("实现无感互联"),
            Some("攻克快照收敛"),
            Some("弱网重放冲突"),
            Some("三端冒烟通过"),
        )
        .unwrap();
    let prompt = system_prompt_of(&store, &conversation_id);
    assert!(prompt.contains("跑通多端同步"), "应包含目标内容:\n{prompt}");
    assert!(
        prompt.contains("核心动力：实现无感互联"),
        "应包含核心动力:\n{prompt}"
    );
    assert!(
        prompt.contains("当前行动：攻克快照收敛"),
        "应包含当前行动:\n{prompt}"
    );
    assert!(
        prompt.contains("当前困难：弱网重放冲突"),
        "应包含当前困难:\n{prompt}"
    );
    assert!(
        prompt.contains("完成判据：三端冒烟通过"),
        "应包含完成判据:\n{prompt}"
    );
    let _ = std::fs::remove_file(path);
}

/// 已归档目标不得注入：那是历史，不是当前追求。
#[test]
fn archived_goals_are_not_injected() {
    use crate::storage::GoalPhase;
    let (store, conversation_id, path) = setup_store();
    let goal = store.create_goal("已经放弃的事", GoalPhase::Mid).unwrap();
    store.archive_goal(&goal.id).unwrap();

    let prompt = system_prompt_of(&store, &conversation_id);
    assert!(
        !prompt.contains("已经放弃的事"),
        "已归档目标不应进上下文：\n{prompt}"
    );
    let _ = std::fs::remove_file(path);
}
