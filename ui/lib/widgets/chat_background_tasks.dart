import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../bridge/api.dart';
import '../bridge/rust_bridge_repository.dart';
import '../l10n/localization.dart';
import '../providers/chat_background_tasks_provider.dart';
import '../providers/conversation_provider.dart';
import '../providers/wiki_provider.dart';
import '../theme/app_theme.dart';
import '../theme/design_tokens.dart';
import '../utils/pretty_time.dart';
import 'app_error_notice.dart';
import 'chat_companion_workspace.dart';
import 'knowledge_page_dialog.dart';

bool _active(ChatBackgroundTaskDto task) =>
    const ['queued', 'running', 'cancelling'].contains(task.status);

bool _completed(ChatBackgroundTaskDto task) =>
    task.status == 'completed' || task.status == 'pending_delivery';

class ChatBackgroundTasksButton extends ConsumerWidget {
  const ChatBackgroundTasksButton({super.key, this.compact = false});
  final bool compact;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final tasks = ref.watch(chatBackgroundTasksProvider).value ?? const [];
    if (tasks.isEmpty) return const SizedBox.shrink();
    final zh = context.l10n.localeName.startsWith('zh');
    final dark = Theme.of(context).brightness == Brightness.dark;
    final running = tasks.any(
      (t) => t.status == 'running' || t.status == 'cancelling',
    );
    final queued = tasks.where((t) => t.status == 'queued').length;
    final active = running || queued > 0;
    final latest = tasks.reduce(
      (a, b) =>
          (a.finishedAt ?? a.createdAt).compareTo(
                b.finishedAt ?? b.createdAt,
              ) >=
              0
          ? a
          : b,
    );
    final latestFailed =
        !active &&
        (latest.status == 'failed' || latest.status == 'interrupted');
    final latestSucceededUnread =
        !active &&
        latest.unread &&
        (latest.status == 'completed' || latest.status == 'pending_delivery');

    final String tooltip;
    final String? activeLabel;
    if (running) {
      activeLabel = zh
          ? '运行中${queued > 0 ? ' · $queued 排队' : ''}'
          : 'Running${queued > 0 ? ' · $queued queued' : ''}';
      tooltip = zh
          ? '对话后台任务：$activeLabel'
          : 'Background chat tasks: $activeLabel';
    } else if (queued > 0) {
      activeLabel = zh ? '$queued 排队' : '$queued queued';
      tooltip = zh
          ? '对话后台任务：$activeLabel'
          : 'Background chat tasks: $activeLabel';
    } else {
      activeLabel = null;
      final latestState = switch (latest.status) {
        'failed' => zh ? '上次运行失败' : 'Last run failed',
        'interrupted' => zh ? '上次运行中断' : 'Last run interrupted',
        'cancelled' => zh ? '上次运行已取消' : 'Last run cancelled',
        _ => zh ? '上次运行已完成' : 'Last run completed',
      };
      tooltip = zh
          ? '后台任务 · $latestState：「${latest.title}」'
          : 'Background tasks · $latestState: “${latest.title}”';
    }

    final isOpen = ref.watch(activeCompanionIdProvider) == 'background_tasks';
    final accented = active || latestSucceededUnread;
    final Color tint;
    if (isOpen || running) {
      tint = AppTheme.accentInk;
    } else if (latestFailed) {
      tint = AppTheme.error;
    } else if (accented) {
      tint = AppTheme.accentPrimary;
    } else {
      tint = AppTheme.textSecondary;
    }

    final fillColor = isOpen
        ? AppTheme.accentPrimary.withValues(alpha: dark ? 0.18 : 0.12)
        : latestFailed
        ? AppTheme.error.withValues(alpha: dark ? 0.12 : 0.08)
        : accented
        ? AppTheme.accentPrimary.withValues(alpha: dark ? 0.16 : 0.10)
        : Colors.transparent;
    final borderColor = isOpen || accented
        ? AppTheme.accentPrimary.withValues(alpha: isOpen ? 0.45 : 0.42)
        : latestFailed
        ? AppTheme.error.withValues(alpha: 0.35)
        : (dark
              ? AppTheme.surface3.withValues(alpha: 0.35)
              : AppTheme.surface3.withValues(alpha: 0.5));

    Widget statusIcon = Icon(
      queued > 0 && !running ? Icons.schedule_rounded : Icons.layers_outlined,
      size: DesignTokens.iconMicro,
      color: tint,
    );
    if (!active && (latestFailed || latestSucceededUnread)) {
      statusIcon = Badge(
        smallSize: 6,
        backgroundColor: latestFailed ? AppTheme.error : AppTheme.accentPrimary,
        child: statusIcon,
      );
    }

    return Tooltip(
      message: tooltip,
      child: Material(
        color: fillColor,
        borderRadius: BorderRadius.circular(8),
        child: InkWell(
          key: const ValueKey('chat-background-tasks-button'),
          onTap: () => showChatCompanion(
            context,
            id: 'background_tasks',
            title: (ctx) => ctx.l10n.localeName.startsWith('zh')
                ? '对话后台任务'
                : 'Background chat tasks',
            builder: (_, embedded) => _TasksDialogBody(embedded: embedded),
          ),
          borderRadius: BorderRadius.circular(8),
          hoverColor: dark
              ? AppTheme.surface3.withValues(alpha: 0.4)
              : AppTheme.surface3.withValues(alpha: 0.6),
          child: Container(
            padding: EdgeInsets.symmetric(
              horizontal: activeLabel == null ? 7 : 8,
              vertical: 4.5,
            ),
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(8),
              border: Border.all(color: borderColor, width: 0.5),
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                if (running)
                  SizedBox.square(
                    dimension: 12,
                    child: CircularProgressIndicator(
                      strokeWidth: 1.8,
                      color: tint,
                    ),
                  )
                else
                  statusIcon,
                if (activeLabel != null) ...[
                  const SizedBox(width: 5),
                  Flexible(
                    child: Text(
                      compact ? '${tasks.length}' : activeLabel,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        fontSize: TypographyTokens.secondary,
                        fontWeight: accented
                            ? FontWeight.w600
                            : FontWeight.w500,
                        color: tint,
                      ),
                    ),
                  ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}

enum _TaskFilter { active, failed, completed, all }

class _TasksDialogBody extends ConsumerStatefulWidget {
  const _TasksDialogBody({required this.embedded});
  final bool embedded;

  @override
  ConsumerState<_TasksDialogBody> createState() => _TasksDialogBodyState();
}

class _TasksDialogBodyState extends ConsumerState<_TasksDialogBody> {
  _TaskFilter _filter = _TaskFilter.active;

  bool _isFailed(ChatBackgroundTaskDto t) =>
      t.status == 'failed' ||
      t.status == 'interrupted' ||
      t.status == 'cancelled';

  bool _matches(ChatBackgroundTaskDto t, _TaskFilter filter) =>
      switch (filter) {
        _TaskFilter.active => _active(t),
        _TaskFilter.failed => _isFailed(t),
        _TaskFilter.completed => _completed(t),
        _TaskFilter.all => true,
      };

  List<ChatBackgroundTaskDto> _ordered(
    List<ChatBackgroundTaskDto> tasks,
    _TaskFilter filter,
  ) {
    final items = tasks.where((t) => _matches(t, filter)).toList();
    items.sort((a, b) {
      final aActive = _active(a);
      final bActive = _active(b);
      if (aActive != bActive) return aActive ? -1 : 1;
      if (aActive) {
        int rank(String s) => switch (s) {
          'running' || 'cancelling' => 0,
          'queued' => 1,
          _ => 2,
        };
        final r = rank(a.status).compareTo(rank(b.status));
        if (r != 0) return r;
        return a.createdAt.compareTo(b.createdAt);
      }
      final ta = a.finishedAt ?? a.startedAt ?? a.createdAt;
      final tb = b.finishedAt ?? b.startedAt ?? b.createdAt;
      return tb.compareTo(ta);
    });
    return items;
  }

  @override
  Widget build(BuildContext context) {
    final zh = context.l10n.localeName.startsWith('zh');
    final dark = Theme.of(context).brightness == Brightness.dark;
    final state = ref.watch(chatBackgroundTasksProvider);
    final tasks = state.value ?? const [];
    final bridge = ref.read(storageRepositoryProvider) as RustBridgeRepository;
    final currentConversationId = ref.watch(selectedConversationIdProvider);

    Future<void> act(Future<void> Function() operation) async {
      try {
        await operation();
        ref.invalidate(chatBackgroundTasksProvider);
      } catch (error) {
        if (context.mounted) {
          showAppError(context, zh ? '更新后台任务' : 'Update task', error);
        }
      }
    }

    if (state.hasError && tasks.isEmpty) {
      return Padding(
        padding: const EdgeInsets.all(14),
        child: AppErrorMessage(
          action: zh ? '读取后台任务' : 'Load tasks',
          error: state.error!,
        ),
      );
    }
    if (tasks.isEmpty) {
      return Padding(
        padding: const EdgeInsets.symmetric(vertical: 28, horizontal: 14),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(Icons.inbox_outlined, size: 32, color: AppTheme.textTertiary),
            const SizedBox(height: 10),
            Text(
              zh ? '当前没有后台任务' : 'No background tasks',
              style: TextStyle(
                fontSize: TypographyTokens.body,
                color: AppTheme.textSecondary,
              ),
            ),
          ],
        ),
      );
    }

    final activeCount = tasks.where(_active).length;
    final failedCount = tasks.where(_isFailed).length;
    final completedCount = tasks.where(_completed).length;
    final visible = _ordered(tasks, _filter);
    final padX = widget.embedded ? 12.0 : 16.0;

    var queuePosition = 0;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: EdgeInsets.fromLTRB(padX, 10, padX, 6),
          child: SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            child: Row(
              children: [
                _FilterTabChip(
                  label: zh ? '进行中' : 'Active',
                  count: activeCount,
                  selected: _filter == _TaskFilter.active,
                  dark: dark,
                  onTap: () => setState(() => _filter = _TaskFilter.active),
                ),
                const SizedBox(width: 6),
                _FilterTabChip(
                  label: zh ? '未完成' : 'Failed',
                  count: failedCount,
                  selected: _filter == _TaskFilter.failed,
                  alertTint: failedCount > 0,
                  dark: dark,
                  onTap: () => setState(() => _filter = _TaskFilter.failed),
                ),
                const SizedBox(width: 6),
                _FilterTabChip(
                  label: zh ? '已完成' : 'Completed',
                  count: completedCount,
                  selected: _filter == _TaskFilter.completed,
                  dark: dark,
                  onTap: () => setState(() => _filter = _TaskFilter.completed),
                ),
                const SizedBox(width: 6),
                _FilterTabChip(
                  label: zh ? '全部' : 'All',
                  count: tasks.length,
                  selected: _filter == _TaskFilter.all,
                  dark: dark,
                  onTap: () => setState(() => _filter = _TaskFilter.all),
                ),
              ],
            ),
          ),
        ),
        Flexible(
          child: SingleChildScrollView(
            padding: EdgeInsets.fromLTRB(padX, 6, padX, 14),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (state.hasError) ...[
                  AppErrorMessage(
                    action: zh ? '读取后台任务' : 'Load tasks',
                    error: state.error!,
                  ),
                  const SizedBox(height: 10),
                ],
                if (visible.isEmpty)
                  Padding(
                    padding: const EdgeInsets.symmetric(vertical: 24),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Text(
                          switch (_filter) {
                            _TaskFilter.active =>
                              zh
                                  ? '当前没有运行中或排队中的任务'
                                  : 'No active or queued tasks',
                            _TaskFilter.failed =>
                              zh ? '近期没有失败或中断的任务' : 'No recent failed tasks',
                            _TaskFilter.completed =>
                              zh ? '近期没有已完成的任务' : 'No recent completed tasks',
                            _TaskFilter.all =>
                              zh ? '当前没有后台任务' : 'No background tasks',
                          },
                          style: TextStyle(
                            fontSize: TypographyTokens.secondary,
                            color: AppTheme.textSecondary,
                          ),
                        ),
                        if (_filter == _TaskFilter.active &&
                            failedCount > 0) ...[
                          const SizedBox(height: 8),
                          TextButton(
                            onPressed: () =>
                                setState(() => _filter = _TaskFilter.failed),
                            child: Text(
                              zh
                                  ? '查看未完成任务 ($failedCount)'
                                  : 'View failed ($failedCount)',
                            ),
                          ),
                        ] else if (_filter == _TaskFilter.active &&
                            completedCount > 0) ...[
                          const SizedBox(height: 8),
                          TextButton(
                            onPressed: () =>
                                setState(() => _filter = _TaskFilter.completed),
                            child: Text(
                              zh
                                  ? '查看已完成任务 ($completedCount)'
                                  : 'View completed ($completedCount)',
                            ),
                          ),
                        ],
                      ],
                    ),
                  )
                else
                  for (var index = 0; index < visible.length; index++) ...[
                    if (index > 0) const SizedBox(height: 10),
                    _TaskCard(
                      task: visible[index],
                      queuePosition: visible[index].status == 'queued'
                          ? ++queuePosition
                          : null,
                      isCurrentConversation:
                          currentConversationId ==
                          visible[index].conversationId,
                      zh: zh,
                      dark: dark,
                      onOpenConversation:
                          currentConversationId == visible[index].conversationId
                          ? null
                          : () async {
                              final task = visible[index];
                              if (!_active(task)) {
                                await act(
                                  () => bridge.acknowledgeChatBackgroundTask(
                                    task.id,
                                  ),
                                );
                              }
                              if (!context.mounted) return;
                              ref
                                  .read(selectedConversationIdProvider.notifier)
                                  .set(task.conversationId);
                              ref
                                  .read(sidebarTabProvider.notifier)
                                  .set(SidebarTab.conversation);
                              if (!widget.embedded) Navigator.of(context).pop();
                            },
                      onOpenPage: visible[index].resultPageSlug == null
                          ? null
                          : () async {
                              final task = visible[index];
                              if (!_active(task)) {
                                await act(
                                  () => bridge.acknowledgeChatBackgroundTask(
                                    task.id,
                                  ),
                                );
                              }
                              if (!context.mounted) return;
                              await showKnowledgePageDialog(
                                context,
                                slug: task.resultPageSlug!,
                              );
                            },
                      onCancel:
                          (visible[index].status == 'queued' ||
                              visible[index].status == 'running')
                          ? () => act(
                              () => bridge.cancelChatBackgroundTask(
                                visible[index].id,
                              ),
                            )
                          : null,
                      onRetry:
                          ((visible[index].status == 'failed' ||
                                  visible[index].status == 'interrupted' ||
                                  visible[index].status == 'cancelled') &&
                              visible[index].resultPageSlug == null &&
                              visible[index].resultMessageId == null)
                          ? () => act(
                              () => bridge.retryChatBackgroundTask(
                                visible[index].id,
                              ),
                            )
                          : null,
                      onDismiss:
                          !_active(visible[index]) && visible[index].unread
                          ? () => act(
                              () => bridge.acknowledgeChatBackgroundTask(
                                visible[index].id,
                              ),
                            )
                          : null,
                    ),
                  ],
              ],
            ),
          ),
        ),
      ],
    );
  }
}

class _FilterTabChip extends StatelessWidget {
  final String label;
  final int count;
  final bool selected;
  final bool alertTint;
  final bool dark;
  final VoidCallback onTap;

  const _FilterTabChip({
    required this.label,
    required this.count,
    required this.selected,
    this.alertTint = false,
    required this.dark,
    required this.onTap,
  });

  @override
  Widget build(BuildContext context) {
    final color = selected
        ? AppTheme.accentInk
        : (alertTint ? AppTheme.error : AppTheme.textSecondary);
    return Material(
      color: selected
          ? AppTheme.accentPrimary.withValues(alpha: dark ? 0.18 : 0.12)
          : Colors.transparent,
      borderRadius: BorderRadius.circular(8),
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(8),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 5),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(8),
            border: Border.all(
              color: selected
                  ? AppTheme.accentPrimary.withValues(alpha: 0.45)
                  : (dark
                        ? AppTheme.surface3.withValues(alpha: 0.4)
                        : AppTheme.surface3.withValues(alpha: 0.55)),
              width: 0.5,
            ),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                label,
                style: TextStyle(
                  fontSize: TypographyTokens.secondary,
                  fontWeight: selected ? FontWeight.w600 : FontWeight.w500,
                  color: color,
                ),
              ),
              if (count > 0) ...[
                const SizedBox(width: 4),
                Text(
                  '$count',
                  style: TextStyle(
                    fontSize: TypographyTokens.micro,
                    fontWeight: FontWeight.w600,
                    color: color.withValues(alpha: 0.85),
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

class _TaskCard extends StatelessWidget {
  final ChatBackgroundTaskDto task;
  final int? queuePosition;
  final bool isCurrentConversation;
  final bool zh;
  final bool dark;
  final VoidCallback? onOpenConversation;
  final VoidCallback? onOpenPage;
  final VoidCallback? onCancel;
  final VoidCallback? onRetry;
  final VoidCallback? onDismiss;

  const _TaskCard({
    required this.task,
    required this.queuePosition,
    required this.isCurrentConversation,
    required this.zh,
    required this.dark,
    this.onOpenConversation,
    this.onOpenPage,
    this.onCancel,
    this.onRetry,
    this.onDismiss,
  });

  @override
  Widget build(BuildContext context) {
    final isRunning = task.status == 'running';
    final statusStyle = _statusStyle(task.status, zh);
    final displayTitle = queuePosition != null
        ? '$queuePosition. ${task.title}'
        : task.title;
    final detail = _detailText(task, zh, context.l10n);
    final error = task.errorText?.trim();
    final surface = isRunning
        ? (dark ? AppTheme.surface3 : AppTheme.surface1)
        : AppTheme.surface2;
    final subtitle = isCurrentConversation
        ? detail
        : (detail.isEmpty
              ? task.conversationTitle
              : '${task.conversationTitle} · $detail');
    final hasActions =
        onOpenPage != null ||
        onOpenConversation != null ||
        onCancel != null ||
        onRetry != null ||
        onDismiss != null;

    return SelectionArea(
      child: Container(
        decoration: BoxDecoration(
          color: surface,
          borderRadius: BorderRadius.circular(12),
          border: isRunning
              ? Border.all(
                  color: AppTheme.accentPrimary.withValues(
                    alpha: dark ? 0.45 : 0.35,
                  ),
                  width: 0.75,
                )
              : DesignTokens.hairlineBorder(dark),
          boxShadow: ShadowTokens.level1(dark),
        ),
        padding: const EdgeInsets.fromLTRB(14, 12, 14, 11),
        child: Material(
          type: MaterialType.transparency,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Padding(
                    padding: const EdgeInsets.only(top: 2),
                    child: _buildLeading(statusStyle.color),
                  ),
                  const SizedBox(width: 9),
                  Expanded(
                    child: Text(
                      displayTitle,
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        fontSize: TypographyTokens.body,
                        fontWeight: FontWeight.w600,
                        height: 1.4,
                        color: AppTheme.textPrimary,
                      ),
                    ),
                  ),
                  const SizedBox(width: 8),
                  _StatusPill(
                    label: statusStyle.label,
                    color: statusStyle.color,
                    dot: !isRunning && task.status != 'cancelling',
                    dark: dark,
                  ),
                ],
              ),
              if (subtitle.isNotEmpty) ...[
                const SizedBox(height: 5),
                Padding(
                  padding: const EdgeInsets.only(left: 25),
                  child: Row(
                    children: [
                      if (!isCurrentConversation) ...[
                        Icon(
                          Icons.chat_bubble_outline,
                          size: 12,
                          color: AppTheme.textTertiary,
                        ),
                        const SizedBox(width: 5),
                      ],
                      Expanded(
                        child: Text(
                          subtitle,
                          maxLines: 2,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                            fontSize: TypographyTokens.secondary,
                            height: 1.4,
                            color: AppTheme.textSecondary,
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              ],
              if (error != null && error.isNotEmpty) ...[
                const SizedBox(height: 8),
                Container(
                  margin: const EdgeInsets.only(left: 25),
                  padding: const EdgeInsets.symmetric(
                    horizontal: 10,
                    vertical: 7,
                  ),
                  decoration: BoxDecoration(
                    color: AppTheme.error.withValues(alpha: dark ? 0.14 : 0.08),
                    borderRadius: BorderRadius.circular(8),
                    border: Border.all(
                      color: AppTheme.error.withValues(alpha: 0.28),
                      width: 0.5,
                    ),
                  ),
                  child: Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Padding(
                        padding: const EdgeInsets.only(top: 2),
                        child: Icon(
                          Icons.error_outline_rounded,
                          size: 13,
                          color: AppTheme.error,
                        ),
                      ),
                      const SizedBox(width: 6),
                      Expanded(
                        child: Text(
                          error,
                          style: TextStyle(
                            fontSize: TypographyTokens.secondary,
                            height: 1.4,
                            color: AppTheme.error,
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              ],
              if (hasActions) ...[
                const SizedBox(height: 8),
                Padding(
                  padding: const EdgeInsets.only(left: 25),
                  child: Wrap(
                    spacing: 8,
                    runSpacing: 6,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      if (onOpenPage != null)
                        FilledButton.tonalIcon(
                          style: FilledButton.styleFrom(
                            visualDensity: VisualDensity.compact,
                            padding: const EdgeInsets.symmetric(
                              horizontal: 10,
                              vertical: 6,
                            ),
                            textStyle: const TextStyle(
                              fontSize: TypographyTokens.secondary,
                              fontWeight: FontWeight.w500,
                            ),
                          ),
                          onPressed: onOpenPage,
                          icon: const Icon(Icons.article_outlined, size: 14),
                          label: Text(zh ? '打开知识页' : 'Open knowledge page'),
                        ),
                      if (onOpenConversation != null)
                        OutlinedButton.icon(
                          style: OutlinedButton.styleFrom(
                            visualDensity: VisualDensity.compact,
                            side: DesignTokens.hairlineSide(dark),
                            padding: const EdgeInsets.symmetric(
                              horizontal: 10,
                              vertical: 6,
                            ),
                            textStyle: const TextStyle(
                              fontSize: TypographyTokens.secondary,
                              fontWeight: FontWeight.w500,
                            ),
                          ),
                          onPressed: onOpenConversation,
                          icon: const Icon(Icons.forum_outlined, size: 14),
                          label: Text(zh ? '前往对话' : 'Open conversation'),
                        ),
                      if (onRetry != null)
                        OutlinedButton.icon(
                          style: OutlinedButton.styleFrom(
                            visualDensity: VisualDensity.compact,
                            side: DesignTokens.hairlineSide(dark),
                            padding: const EdgeInsets.symmetric(
                              horizontal: 10,
                              vertical: 6,
                            ),
                            textStyle: const TextStyle(
                              fontSize: TypographyTokens.secondary,
                              fontWeight: FontWeight.w500,
                            ),
                          ),
                          onPressed: onRetry,
                          icon: const Icon(Icons.refresh_rounded, size: 14),
                          label: Text(
                            task.status == 'interrupted'
                                ? (zh ? '继续' : 'Continue')
                                : task.status == 'cancelled'
                                ? (zh ? '重新运行' : 'Run again')
                                : (zh ? '重试' : 'Retry'),
                          ),
                        ),
                      if (onCancel != null)
                        TextButton.icon(
                          style: TextButton.styleFrom(
                            visualDensity: VisualDensity.compact,
                            foregroundColor: task.status == 'running'
                                ? AppTheme.error
                                : AppTheme.textSecondary,
                            padding: const EdgeInsets.symmetric(
                              horizontal: 8,
                              vertical: 6,
                            ),
                            textStyle: const TextStyle(
                              fontSize: TypographyTokens.secondary,
                              fontWeight: FontWeight.w500,
                            ),
                          ),
                          onPressed: onCancel,
                          icon: Icon(
                            task.status == 'queued'
                                ? Icons.close_rounded
                                : Icons.stop_circle_outlined,
                            size: 14,
                          ),
                          label: Text(
                            task.status == 'queued'
                                ? (zh ? '取消排队' : 'Cancel queued task')
                                : (zh ? '停止' : 'Stop'),
                          ),
                        ),
                      if (onDismiss != null)
                        TextButton(
                          style: TextButton.styleFrom(
                            visualDensity: VisualDensity.compact,
                            foregroundColor: AppTheme.textSecondary,
                            padding: const EdgeInsets.symmetric(
                              horizontal: 8,
                              vertical: 6,
                            ),
                            textStyle: const TextStyle(
                              fontSize: TypographyTokens.secondary,
                              fontWeight: FontWeight.w500,
                            ),
                          ),
                          onPressed: onDismiss,
                          child: Text(zh ? '已阅' : 'Dismiss'),
                        ),
                    ],
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildLeading(Color color) {
    if (task.status == 'running' || task.status == 'cancelling') {
      return SizedBox.square(
        dimension: 16,
        child: CircularProgressIndicator(strokeWidth: 2, color: color),
      );
    }
    final icon = switch (task.status) {
      'queued' => Icons.schedule_rounded,
      'pending_delivery' => Icons.schedule_send_outlined,
      'completed' => Icons.check_circle_outline_rounded,
      'cancelled' => Icons.cancel_outlined,
      _ => Icons.error_outline_rounded,
    };
    return Icon(icon, size: 16, color: color);
  }
}

class _StatusPill extends StatelessWidget {
  final String label;
  final Color color;
  final bool dot;
  final bool dark;

  const _StatusPill({
    required this.label,
    required this.color,
    this.dot = false,
    required this.dark,
  });

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
      decoration: BoxDecoration(
        color: color.withValues(alpha: dark ? 0.14 : 0.09),
        borderRadius: BorderRadius.circular(6),
        border: Border.all(
          color: color.withValues(alpha: dark ? 0.28 : 0.20),
          width: 0.5,
        ),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (dot) ...[
            Container(
              width: 5,
              height: 5,
              decoration: BoxDecoration(color: color, shape: BoxShape.circle),
            ),
            const SizedBox(width: 5),
          ],
          Text(
            label,
            style: TextStyle(
              fontSize: TypographyTokens.micro,
              fontWeight: FontWeight.w500,
              color: color,
            ),
          ),
        ],
      ),
    );
  }
}

({String label, Color color}) _statusStyle(
  String status,
  bool zh,
) => switch (status) {
  'running' => (label: zh ? '运行中' : 'Running', color: AppTheme.accentInk),
  'queued' => (label: zh ? '排队中' : 'Queued', color: AppTheme.warning),
  'cancelling' => (label: zh ? '正在停止' : 'Stopping', color: AppTheme.warning),
  'pending_delivery' => (
    label: zh ? '已生成' : 'Page ready',
    color: AppTheme.accentInk,
  ),
  'completed' => (label: zh ? '已完成' : 'Completed', color: AppTheme.success),
  'cancelled' => (
    label: zh ? '已取消' : 'Cancelled',
    color: AppTheme.textTertiary,
  ),
  'interrupted' => (label: zh ? '已中断' : 'Interrupted', color: AppTheme.error),
  'failed' => (label: zh ? '未完成' : 'Incomplete', color: AppTheme.error),
  _ => (label: status, color: AppTheme.textSecondary),
};

String _detailText(
  ChatBackgroundTaskDto task,
  bool zh,
  AppLocalizations strings,
) {
  final phaseLabel = switch (task.status) {
    'queued' => zh ? '等待执行' : 'Waiting in queue',
    'cancelling' => zh ? '正在停止生成' : 'Stopping',
    'pending_delivery' =>
      zh
          ? '知识页可打开；结果通知将在本轮回复结束后发送'
          : 'Page available; notification follows the current reply',
    'completed' => zh ? '已整理完成' : 'Synthesis complete',
    'cancelled' => zh ? '已手动取消' : 'Cancelled',
    'interrupted' => zh ? '进程中断，未自动重放' : 'Interrupted',
    'failed' => zh ? '未能完成整理' : 'Incomplete',
    _ => switch (task.phase) {
      'discovering' => zh ? '检索资料' : 'Finding sources',
      'writing_background_result' => zh ? '撰写整理' : 'Writing synthesis',
      'checking_knowledge_answer' => zh ? '核验依据' : 'Checking evidence',
      'verifying_evidence' => zh ? '补读已定位的依据' : 'Reading identified evidence',
      _ => zh ? '阅读与整理资料' : 'Reading and summarizing',
    },
  };
  final started = DateTime.tryParse(task.startedAt ?? '');
  final elapsed = started == null || task.status != 'running'
      ? ''
      : ' · ${DateTime.now().difference(started).inSeconds}s';
  var requests = 0;
  var repairText = '';
  try {
    final decoded = jsonDecode(task.progressJson);
    if (decoded is Map) {
      requests = (decoded['requests'] as num?)?.toInt() ?? 0;
      if (task.status == 'running') {
        repairText = switch (decoded['repair_action']) {
          'verify_evidence' =>
            zh ? ' · 核验具体资料缺口' : ' · Verifying an evidence gap',
          'disclose_evidence_gap' =>
            zh ? ' · 说明资料不足与适用边界' : ' · Clarifying evidence limits',
          'revise_answer' =>
            zh ? ' · 根据核验结果修订正文' : ' · Revising against review findings',
          _ => '',
        };
      }
    }
  } catch (_) {}
  final requestText = requests > 0
      ? (zh ? ' · $requests 次请求' : ' · $requests requests')
      : '';
  final when = prettyTimestamp(
    task.finishedAt ?? task.startedAt ?? task.createdAt,
    strings: strings,
  );
  final whenText = when == null ? '' : ' · $when';
  return '$phaseLabel$repairText$elapsed$requestText$whenText';
}
