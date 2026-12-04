import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../models/goal.dart';
import '../models/goal_workspace.dart';
import '../models/plan.dart';
import '../bridge/rust_bridge_repository.dart';
import 'state_holder.dart';

/// 目标页选中的目标 ID：左栏工作台清单（GoalWorkbenchPanel）与主区
/// 详情/讨论面板共享，两栏渲染同一目标。null = 未选中（主区显占位指引）。
final selectedGoalIdProvider = NotifierProvider<StateHolder<String?>, String?>(
  () => StateHolder(null),
);

/// 航向偏离校准提醒（Compass Nudge，FR-PES-005-04）。
/// 订阅 `RustBridgeRepository.activeCompassNudge` 的实时值。
final activeCompassNudgeProvider = Provider<GoalCompassNudge?>((ref) {
  final repo = ref.watch(storageRepositoryProvider);
  if (repo is! RustBridgeRepository) return null;
  final nudgeNotifier = repo.activeCompassNudge;
  void onChange() => ref.invalidateSelf();
  nudgeNotifier.addListener(onChange);
  ref.onDispose(() => nudgeNotifier.removeListener(onChange));
  return nudgeNotifier.value;
});

/// 活跃目标（最多 3 条，按近期→中期→长远排序）
final activeGoalsProvider = FutureProvider<List<Goal>>((ref) async {
  final bridge = ref.read(storageRepositoryProvider) as RustBridgeRepository;
  return await bridge.listActiveGoals();
});

/// 已归档目标（历史所有非活跃，含暂停与达成）
final archivedGoalsProvider = FutureProvider<List<Goal>>((ref) async {
  final bridge = ref.read(storageRepositoryProvider) as RustBridgeRepository;
  return await bridge.listArchivedGoals();
});

/// 暂停搁置的目标（可随时唤醒复活）
final pausedGoalsProvider = FutureProvider<List<Goal>>((ref) async {
  final bridge = ref.read(storageRepositoryProvider) as RustBridgeRepository;
  return await bridge.listPausedGoals();
});

/// 已达成的目标（成就勋章）
final completedGoalsProvider = FutureProvider<List<Goal>>((ref) async {
  final bridge = ref.read(storageRepositoryProvider) as RustBridgeRepository;
  return await bridge.listCompletedGoals();
});

/// 一条计划的看板快照（意图 / 当前步 / 进度 / 下一步预告）。
class PlanBoardEntry {
  const PlanBoardEntry({
    required this.plan,
    required this.activeStep,
    required this.nextStep,
    required this.doneCount,
    required this.totalCount,
  });

  final GoalPlan plan;
  final Goal? activeStep;

  /// 等待队列里最靠前的一步（下一步预告；活跃空位出现时由 AI 提议激活）。
  final Goal? nextStep;
  final int doneCount;
  final int totalCount;

  /// 选中联动锚：优先当前步，其次下一步。
  String? get focusGoalId => activeStep?.id ?? nextStep?.id;
}

/// 计划看板（P3）：推进中的计划各一卡，附当前步与下一步预告。
/// 步骤就是 goals 行——跟随目标清单变化自动刷新。
final planBoardProvider = FutureProvider<List<PlanBoardEntry>>((ref) async {
  ref.watch(activeGoalsProvider);
  ref.watch(pausedGoalsProvider);
  ref.watch(completedGoalsProvider);
  final repo = ref.read(storageRepositoryProvider);
  if (repo is! RustBridgeRepository) return const [];
  final plans = await repo.listPlans();
  final entries = <PlanBoardEntry>[];
  for (final plan in plans) {
    if (!plan.isActive) {
      continue; // 看板只呈现推进中的计划；暂停/达成的步骤仍在其目标清单中
    }
    final steps = await repo.listPlanSteps(plan.id);
    Goal? active;
    Goal? next;
    var done = 0;
    for (final step in steps) {
      if (step.status == GoalStatus.active && active == null) active = step;
      if (step.status == GoalStatus.paused && next == null) next = step;
      if (step.status == GoalStatus.completed) done += 1;
    }
    entries.add(
      PlanBoardEntry(
        plan: plan,
        activeStep: active,
        nextStep: next,
        doneCount: done,
        totalCount: steps.length,
      ),
    );
  }
  return entries;
});

/// 立项工作室（AI 立项/拆解专用保留会话）的 id：既作「目标页主区选中项」
/// 的哨兵值，也作 AI 面板预填草稿的 scope 键。与后端
/// `GOAL_STUDIO_CONVERSATION_ID` 保持一致；它不出现在普通对话清单里。
const String goalStudioId = 'goal-studio';

/// 目标页 AI 面板的预填草稿（目标讨论与立项工作室共用）。
///
/// 键为面板 scope（目标 id 或 [goalStudioId]）；写入后由面板填入输入框并
/// 聚焦，**绝不自动发送**——用户可改可发。
///
/// 刻意不用 autoDispose：入口常在面板尚未挂载时写入（例如点「和 AI 拆解」
/// 才把主区切到工作室），自动销毁会把还没读到的种子丢掉。
final goalPanelSeedProvider =
    NotifierProvider.family<StateHolder<String?>, String?, String>(
      (scope) => StateHolder<String?>(null),
    );

/// 单条目标的执行工作区（清单与沉淀产出物/草稿）。
final goalWorkspaceProvider = FutureProvider.family<GoalWorkspace, String>((
  ref,
  goalId,
) async {
  final repo = ref.read(storageRepositoryProvider);
  if (repo is! RustBridgeRepository) return const GoalWorkspace();
  return repo.getGoalWorkspace(goalId);
});

/// 目标关联的参考知识页（最多 3 篇，AI 讨论时自动注入）。
final goalReferencesProvider =
    FutureProvider.family<GoalReferencesData, String>((ref, goalId) async {
      final repo = ref.read(storageRepositoryProvider);
      if (repo is! RustBridgeRepository) return const GoalReferencesData();
      return repo.getGoalReferences(goalId);
    });

/// 用户的规划档案（「关于我」profile/me）。
final planningProfileProvider = FutureProvider<PlanningProfile>((ref) async {
  final repo = ref.read(storageRepositoryProvider);
  if (repo is! RustBridgeRepository) return const PlanningProfile();
  return repo.getPlanningProfile();
});
