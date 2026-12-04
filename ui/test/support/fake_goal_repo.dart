import 'package:elsewhen_ui/bridge/api.dart' show ChatProposalDto, GoalDto;
import 'package:elsewhen_ui/bridge/rust_bridge_repository.dart';
import 'package:elsewhen_ui/models/conversation.dart';
import 'package:elsewhen_ui/models/goal.dart';
import 'package:elsewhen_ui/models/goal_workspace.dart';

/// 目标相关 widget 测试共用的桥接 fake：不触碰真实桥接。
///
/// - durable 能力全关（`supportsChatRuns` / `supportsChatQueue` = false），
///   目标讨论面板走非 durable 兼容路径；
/// - `ensureGoalChat` 返回确定性会话（id = `goal-conv-<goalId>`），
///   覆盖真实桥接调用；
/// - `listChatProposals` 覆写为空，让面板头部 ChatProposalReviewButton
///   探测不落到真实桥接；
/// - `createGoal` 捕获愿景文本，供「新建目标」底部表单落库断言。
class FakeGoalChatRepo extends RustBridgeRepository {
  FakeGoalChatRepo()
      : super(runBackgroundWorker: false, runChatQueueWorker: false);

  @override
  bool get supportsChatRuns => false;

  @override
  bool get supportsChatQueue => false;

  @override
  Future<Conversation> ensureGoalChat(String goalId) async => Conversation(
        id: 'goal-conv-$goalId',
        title: '目标讨论',
        tag: 'diary',
        createdAt: DateTime(2026),
        updatedAt: DateTime(2026),
        messageCount: 0,
        goalId: goalId,
      );

  /// 立项工作室（保留会话）：与后端一致返回固定 id，不绑定具体目标。
  @override
  Future<Conversation> ensureGoalStudio() async => Conversation(
        id: 'goal-studio',
        title: '目标工作室',
        tag: 'idea',
        createdAt: DateTime(2026),
        updatedAt: DateTime(2026),
        messageCount: 0,
      );

  @override
  Future<List<Message>> listMessages(String conversationId) async => messages;

  /// 非 durable 兼容路径的同步生成回复（选项块 UI 测试用）。
  @override
  Future<String> generateReply(
    String conversationId, {
    String? providerType,
  }) async =>
      reply;

  /// 选项块 UI 测试：预置带 elsewhen-choices 块的助手消息 / 生成回复。
  List<Message> messages = const [];
  String reply = '';

  @override
  Future<Message> sendMessage(
    String conversationId,
    String role,
    String content, {
    String? parentMessageId,
  }) async {
    final saved = Message(
      id: 'm-${(messages.length + 1).toRadixString(36)}',
      conversationId: conversationId,
      role: MessageRole.fromString(role),
      content: content,
      createdAt: DateTime(2026),
    );
    messages = [...messages, saved];
    return saved;
  }

  @override
  Future<List<ChatProposalDto>> listChatProposals(
    String? conversationId, {
    int offset = 0,
    int limit = 25,
  }) async => const [];

  /// 最近一次 createGoal 的愿景文本（null = 尚未调用）。
  String? createdContent;

  @override
  Future<Goal> createGoal({
    required String content,
    required GoalPhase phase,
    String? why,
    String? currentFocus,
    String? blocker,
    String? doneCriteria,
  }) async {
    createdContent = content;
    return Goal.fromDto(GoalDto(
      id: 'g-created',
      content: content,
      phase: phase.wire,
      status: 'active',
      why: why,
      currentFocus: currentFocus,
      blocker: blocker,
      doneCriteria: doneCriteria,
      createdAt: '2026-11-04T00:00:00Z',
      updatedAt: '2026-11-04T00:00:00Z',
    ));
  }

  final Map<String, GoalWorkspace> _workspaces = {};
  final Map<String, List<GoalReference>> _references = {};
  List<GoalReference> availableReferences = const [];
  PlanningProfile planningProfile = const PlanningProfile();
  int _nextId = 1;

  @override
  Future<GoalWorkspace> getGoalWorkspace(String goalId) async =>
      _workspaces[goalId] ?? const GoalWorkspace();

  @override
  Future<GoalWorkspace> addGoalChecklistItems(
    String goalId,
    List<String> texts,
  ) async {
    final current = _workspaces[goalId] ?? const GoalWorkspace();
    final added = [
      for (final t in texts)
        if (t.trim().isNotEmpty)
          GoalChecklistItem(
            id: 'c-${_nextId++}',
            text: t.trim(),
            done: false,
            createdAt: DateTime(2026),
          ),
    ];
    final next = GoalWorkspace(
      checklist: [...current.checklist, ...added],
      deliverables: current.deliverables,
    );
    _workspaces[goalId] = next;
    return next;
  }

  @override
  Future<GoalWorkspace> toggleGoalChecklistItem(
    String goalId,
    String itemId,
    bool done,
  ) async {
    final current = _workspaces[goalId] ?? const GoalWorkspace();
    final next = GoalWorkspace(
      checklist: [
        for (final item in current.checklist)
          if (item.id == itemId)
            GoalChecklistItem(
              id: item.id,
              text: item.text,
              done: done,
              createdAt: item.createdAt,
            )
          else
            item,
      ],
      deliverables: current.deliverables,
    );
    _workspaces[goalId] = next;
    return next;
  }

  @override
  Future<GoalWorkspace> updateGoalChecklistItem(
    String goalId,
    String itemId,
    String text,
  ) async {
    final current = _workspaces[goalId] ?? const GoalWorkspace();
    final next = GoalWorkspace(
      checklist: [
        for (final item in current.checklist)
          if (item.id == itemId)
            GoalChecklistItem(
              id: item.id,
              text: text.trim(),
              done: item.done,
              createdAt: item.createdAt,
            )
          else
            item,
      ],
      deliverables: current.deliverables,
    );
    _workspaces[goalId] = next;
    return next;
  }

  @override
  Future<GoalWorkspace> deleteGoalChecklistItem(
    String goalId,
    String itemId,
  ) async {
    final current = _workspaces[goalId] ?? const GoalWorkspace();
    final next = GoalWorkspace(
      checklist: current.checklist.where((i) => i.id != itemId).toList(),
      deliverables: current.deliverables,
    );
    _workspaces[goalId] = next;
    return next;
  }

  @override
  Future<GoalWorkspace> saveGoalDeliverable({
    required String goalId,
    String? deliverableId,
    required String title,
    required String content,
    String? sourceMessageId,
  }) async {
    final current = _workspaces[goalId] ?? const GoalWorkspace();
    final list = [...current.deliverables];
    if (deliverableId != null) {
      final idx = list.indexWhere((d) => d.id == deliverableId);
      if (idx >= 0) {
        list[idx] = GoalDeliverable(
          id: deliverableId,
          title: title.trim(),
          content: content.trim(),
          sourceMessageId: list[idx].sourceMessageId,
          updatedAt: DateTime(2026),
        );
      }
    } else {
      list.insert(
        0,
        GoalDeliverable(
          id: 'd-${_nextId++}',
          title: title.trim(),
          content: content.trim(),
          sourceMessageId: sourceMessageId,
          updatedAt: DateTime(2026),
        ),
      );
    }
    final next = GoalWorkspace(checklist: current.checklist, deliverables: list);
    _workspaces[goalId] = next;
    return next;
  }

  @override
  Future<GoalWorkspace> deleteGoalDeliverable(
    String goalId,
    String deliverableId,
  ) async {
    final current = _workspaces[goalId] ?? const GoalWorkspace();
    final next = GoalWorkspace(
      checklist: current.checklist,
      deliverables: current.deliverables
          .where((d) => d.id != deliverableId)
          .toList(),
    );
    _workspaces[goalId] = next;
    return next;
  }

  @override
  Future<GoalReferencesData> getGoalReferences(String goalId) async =>
      GoalReferencesData(pages: _references[goalId] ?? const []);

  @override
  Future<List<GoalReference>> findGoalReferences(String query) async {
    final q = query.trim().toLowerCase();
    if (q.isEmpty) return availableReferences;
    return availableReferences
        .where(
          (r) =>
              r.title.toLowerCase().contains(q) ||
              r.summary.toLowerCase().contains(q),
        )
        .toList();
  }

  @override
  Future<void> saveGoalReferences({
    required String goalId,
    required List<String> pageIds,
    String? expectedUpdatedAt,
  }) async {
    _references[goalId] = [
      for (final id in pageIds)
        ...availableReferences.where((r) => r.id == id),
    ];
  }

  @override
  Future<PlanningProfile> getPlanningProfile() async => planningProfile;

  @override
  Future<void> savePlanningProfile(PlanningProfile profile) async {
    planningProfile = profile;
  }
}
