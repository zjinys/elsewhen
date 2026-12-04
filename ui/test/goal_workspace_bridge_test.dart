import 'package:elsewhen_ui/models/goal.dart';
import 'package:elsewhen_ui/models/goal_workspace.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/isolated_bridge.dart';

void main() {
  test('goal workspace checklist, deliverables and profile cross isolated bridge', () async {
    final repo = await createIsolatedBridge();
    final goal = await repo.createGoal(
      content: '上线并完成首次精准触达',
      phase: GoalPhase.near,
    );

    final empty = await repo.getGoalWorkspace(goal.id);
    expect(empty.checklist, isEmpty);
    expect(empty.deliverables, isEmpty);

    var ws = await repo.addGoalChecklistItems(goal.id, ['上架闲鱼', '发3篇笔记']);
    expect(ws.checklist.length, 2);

    final firstId = ws.checklist.first.id;
    ws = await repo.toggleGoalChecklistItem(goal.id, firstId, true);
    expect(ws.checklist.first.done, isTrue);

    ws = await repo.updateGoalChecklistItem(goal.id, firstId, '上架闲鱼并置顶');
    expect(ws.checklist.first.text, '上架闲鱼并置顶');

    ws = await repo.saveGoalDeliverable(
      goalId: goal.id,
      title: '闲鱼文案',
      content: '9.9元爆款SOP',
      sourceMessageId: 'm-1',
    );
    expect(ws.deliverables.length, 1);
    final delivId = ws.deliverables.first.id;

    ws = await repo.saveGoalDeliverable(
      goalId: goal.id,
      deliverableId: delivId,
      title: '闲鱼终稿',
      content: '更新后的SOP正文',
    );
    expect(ws.deliverables.first.title, '闲鱼终稿');
    expect(ws.deliverables.first.content, '更新后的SOP正文');

    ws = await repo.deleteGoalChecklistItem(goal.id, firstId);
    expect(ws.checklist.length, 1);

    ws = await repo.deleteGoalDeliverable(goal.id, delivId);
    expect(ws.deliverables, isEmpty);

    // 确认 goal_workspace 不混入待办 work_item 历史，也不进知识库列表
    final workItems = await repo.listWikiPages(kind: 'work_item');
    expect(workItems, isEmpty);

    await repo.savePlanningProfile(
      const PlanningProfile(
        skills: '全栈开发',
        resources: '已有内容积累',
        limits: '每天2小时',
        preferences: '先跑最小闭环',
      ),
    );
    final loadedProfile = await repo.getPlanningProfile();
    expect(loadedProfile.skills, '全栈开发');
    expect(loadedProfile.limits, '每天2小时');
  });
}
