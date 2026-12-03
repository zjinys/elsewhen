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
    final strings = context.l10n;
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
      activeLabel = queued > 0
          ? strings.backgroundTaskRunningQueued(queued)
          : strings.backgroundTaskRunning;
      tooltip = strings.backgroundTaskTooltip(activeLabel);
    } else if (queued > 0) {
      activeLabel = strings.backgroundTaskQueued(queued);
      tooltip = strings.backgroundTaskTooltip(activeLabel);
    } else {
      activeLabel = null;
      final latestState = switch (latest.status) {
        'failed' => strings.backgroundTaskLastRunFailed,
        'interrupted' => strings.backgroundTaskLastRunInterrupted,
        'cancelled' => strings.backgroundTaskLastRunCancelled,
        _ => strings.backgroundTaskLastRunCompleted,
      };
      tooltip = strings.backgroundTaskLatest(latestState, latest.title);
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
            title: (ctx) => ctx.l10n.backgroundTaskTitle,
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
    final strings = context.l10n;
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
          showAppError(context, strings.backgroundTaskUpdateTask, error);
        }
      }
    }

    if (state.hasError && tasks.isEmpty) {
      return Padding(
        padding: const EdgeInsets.all(14),
        child: AppErrorMessage(
          action: strings.backgroundTaskLoadTasks,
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
              strings.backgroundTaskNoBackgroundTasks,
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
                  label: strings.backgroundTaskActive,
                  count: activeCount,
                  selected: _filter == _TaskFilter.active,
                  dark: dark,
                  onTap: () => setState(() => _filter = _TaskFilter.active),
                ),
                const SizedBox(width: 6),
                _FilterTabChip(
                  label: strings.backgroundTaskFailed,
                  count: failedCount,
                  selected: _filter == _TaskFilter.failed,
                  alertTint: failedCount > 0,
                  dark: dark,
                  onTap: () => setState(() => _filter = _TaskFilter.failed),
                ),
                const SizedBox(width: 6),
                _FilterTabChip(
                  label: strings.completed,
                  count: completedCount,
                  selected: _filter == _TaskFilter.completed,
                  dark: dark,
                  onTap: () => setState(() => _filter = _TaskFilter.completed),
                ),
                const SizedBox(width: 6),
                _FilterTabChip(
                  label: strings.l6All778fc,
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
                    action: strings.backgroundTaskLoadTasks,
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
                              strings.backgroundTaskNoActiveOrQueuedTasks,
                            _TaskFilter.failed =>
                              strings.backgroundTaskNoRecentFailedTasks,
                            _TaskFilter.completed =>
                              strings.backgroundTaskNoRecentCompletedTasks,
                            _TaskFilter.all =>
                              strings.backgroundTaskNoBackgroundTasks,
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
                              strings.backgroundTaskViewFailed(failedCount),
                            ),
                          ),
                        ] else if (_filter == _TaskFilter.active &&
                            completedCount > 0) ...[
                          const SizedBox(height: 8),
                          TextButton(
                            onPressed: () =>
                                setState(() => _filter = _TaskFilter.completed),
                            child: Text(
                              strings.backgroundTaskViewCompleted(
                                completedCount,
                              ),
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
    final strings = context.l10n;
    final statusStyle = _statusStyle(task.status, strings);
    final displayTitle = queuePosition != null
        ? '$queuePosition. ${task.title}'
        : task.title;
    final detail = _detailText(task, strings);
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
                          label: Text(strings.artifactOpenPage),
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
                          label: Text(strings.backgroundTaskOpenConversation),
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
                                ? (strings.entityContinue)
                                : task.status == 'cancelled'
                                ? (strings.backgroundTaskRunAgain)
                                : (strings.retry),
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
                                ? (strings.backgroundTaskCancelQueuedTask)
                                : (strings.backgroundTaskStop),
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
                          child: Text(strings.backgroundTaskDismiss),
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
  AppLocalizations strings,
) => switch (status) {
  'running' => (
    label: strings.backgroundTaskRunning,
    color: AppTheme.accentInk,
  ),
  'queued' => (
    label: strings.backgroundTaskQueuedState,
    color: AppTheme.warning,
  ),
  'cancelling' => (
    label: strings.backgroundTaskStopping,
    color: AppTheme.warning,
  ),
  'pending_delivery' => (
    label: strings.backgroundTaskPageReady,
    color: AppTheme.accentInk,
  ),
  'completed' => (label: strings.completed, color: AppTheme.success),
  'cancelled' => (
    label: strings.backgroundTaskCancelled,
    color: AppTheme.textTertiary,
  ),
  'interrupted' => (
    label: strings.backgroundTaskInterrupted,
    color: AppTheme.error,
  ),
  'failed' => (label: strings.backgroundTaskIncomplete, color: AppTheme.error),
  _ => (label: status, color: AppTheme.textSecondary),
};

String _detailText(ChatBackgroundTaskDto task, AppLocalizations strings) {
  final phaseLabel = switch (task.status) {
    'queued' => strings.backgroundTaskWaitingInQueue,
    'cancelling' => strings.backgroundTaskStoppingDetail,
    'pending_delivery' =>
      strings.backgroundTaskPageAvailableNotificationFollowsTheCurrentReply,
    'completed' => strings.backgroundTaskSynthesisComplete,
    'cancelled' => strings.backgroundTaskCancelledDetail,
    'interrupted' => strings.backgroundTaskInterruptedDetail,
    'failed' => strings.backgroundTaskIncompleteDetail,
    _ => switch (task.phase) {
      'discovering' => strings.backgroundTaskFindingSources,
      'writing_background_result' => strings.backgroundTaskWritingSynthesis,
      'checking_knowledge_answer' => strings.backgroundTaskCheckingEvidence,
      'verifying_evidence' => strings.backgroundTaskReadingIdentifiedEvidence,
      _ => strings.backgroundTaskReadingAndSummarizing,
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
          'verify_evidence' => strings.backgroundTaskVerifyingAnEvidenceGap,
          'disclose_evidence_gap' =>
            strings.backgroundTaskClarifyingEvidenceLimits,
          'revise_answer' =>
            strings.backgroundTaskRevisingAgainstReviewFindings,
          _ => '',
        };
      }
    }
  } catch (_) {}
  final requestText = requests > 0
      ? (strings.backgroundTaskRequests(requests))
      : '';
  final when = prettyTimestamp(
    task.finishedAt ?? task.startedAt ?? task.createdAt,
    strings: strings,
  );
  final whenText = when == null ? '' : ' · $when';
  return '$phaseLabel$repairText$elapsed$requestText$whenText';
}
