part of '../todo_view.dart';

//! 待办条目（勾选/编辑/删除 + 展开详情）

class _TodoItem extends StatelessWidget {
  final Todo todo;
  final VoidCallback onToggle;
  final VoidCallback onDelete;
  final VoidCallback onEdit;
  final VoidCallback onResults;
  final VoidCallback? onOpenWiki;
  final VoidCallback? onOpenWorkItem;

  const _TodoItem({
    required this.todo,
    required this.onToggle,
    required this.onDelete,
    required this.onEdit,
    required this.onResults,
    this.onOpenWiki,
    this.onOpenWorkItem,
  });

  @override
  Widget build(BuildContext context) {
    final priorityColor = switch (todo.priority) {
      'high' => AppTheme.error,
      'low' => AppTheme.textTertiary,
      _ => AppTheme.accentPrimary,
    };
    return Material(
      color: Colors.transparent,
      child: InkWell(
        onTap: onOpenWorkItem ?? onToggle,
        borderRadius: BorderRadius.circular(8),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 7),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              // 勾选框
              Padding(
                padding: const EdgeInsets.only(top: 1),
                child: InkWell(
                  onTap: onToggle,
                  borderRadius: BorderRadius.circular(AppTheme.radiusFull),
                  child: Padding(
                    padding: const EdgeInsets.all(2),
                    child: Icon(
                      todo.isDone
                          ? Icons.check_circle
                          : Icons.radio_button_unchecked,
                      size: DesignTokens.icon,
                      color: todo.isDone
                          ? AppTheme.accentPrimary
                          : AppTheme.textTertiary,
                    ),
                  ),
                ),
              ),
              const SizedBox(width: AppTheme.space2),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        if (todo.priority != 'normal') ...[
                          Container(
                            width: 6,
                            height: 6,
                            decoration: BoxDecoration(
                              color: priorityColor,
                              shape: BoxShape.circle,
                            ),
                          ),
                          const SizedBox(width: 4),
                        ],
                        Expanded(
                          child: Text(
                            todo.title,
                            style: TextStyle(
                              color: AppTheme.textPrimary,
                              fontSize: TypographyTokens.body,
                              fontWeight: FontWeight.w500,
                              decoration: todo.isDone
                                  ? TextDecoration.lineThrough
                                  : null,
                              decorationColor: AppTheme.textTertiary,
                            ),
                          ),
                        ),
                      ],
                    ),
                    if ((todo.dueAt != null && todo.dueAt!.isNotEmpty) ||
                        (todo.note != null && todo.note!.isNotEmpty) ||
                        onOpenWiki != null) ...[
                      const SizedBox(height: 2),
                      Wrap(
                        spacing: 8,
                        runSpacing: 4,
                        crossAxisAlignment: WrapCrossAlignment.center,
                        children: [
                          if (onOpenWiki != null)
                            InkWell(
                              onTap: onOpenWiki,
                              child: Padding(
                                padding: const EdgeInsets.only(right: 8),
                                child: Row(
                                  mainAxisSize: MainAxisSize.min,
                                  children: [
                                    Icon(
                                      Icons.menu_book_outlined,
                                      size: DesignTokens.iconMicro,
                                      color: AppTheme.accentPrimary,
                                    ),
                                    const SizedBox(width: 3),
                                    Text(
                                      context.l10n.knowledgePage,
                                      style: TextStyle(
                                        fontSize: TypographyTokens.micro,
                                        color: AppTheme.accentPrimary,
                                      ),
                                    ),
                                  ],
                                ),
                              ),
                            ),
                          if (todo.reminder)
                            Padding(
                              padding: const EdgeInsets.only(right: 8),
                              child: Icon(
                                Icons.alarm,
                                size: DesignTokens.iconMicro,
                                color: AppTheme.accentPrimary,
                              ),
                            ),
                          if (todo.dueAt != null && todo.dueAt!.isNotEmpty)
                            Text(
                              todo.reminder
                                  ? context.l10n.todoReminderDate(
                                      _fmtDate(context, todo.dueAt!),
                                    )
                                  : context.l10n.todoDueDate(
                                      _fmtDate(context, todo.dueAt!),
                                    ),
                              style: TextStyle(
                                fontSize: TypographyTokens.micro,
                                color: AppTheme.textTertiary,
                              ),
                            ),
                          if (todo.note != null && todo.note!.isNotEmpty)
                            Text(
                              todo.note!,
                              maxLines: 2,
                              overflow: TextOverflow.ellipsis,
                              style: TextStyle(
                                fontSize: TypographyTokens.micro,
                                color: AppTheme.textTertiary,
                              ),
                            ),
                        ],
                      ),
                    ],
                  ],
                ),
              ),
              PopupMenuButton<String>(
                padding: EdgeInsets.zero,
                constraints: const BoxConstraints(),
                splashRadius: 16,
                icon: Icon(
                  Icons.more_horiz,
                  size: DesignTokens.iconMicro,
                  color: AppTheme.textTertiary,
                ),
                color: AppTheme.surface2,
                onSelected: (action) {
                  switch (action) {
                    case 'results':
                      onResults();
                    case 'edit':
                      onEdit();
                    case 'delete':
                      onDelete();
                  }
                },
                itemBuilder: (context) => [
                  PopupMenuItem(
                    value: 'results',
                    child: Text(context.l10n.taskResults),
                  ),
                  PopupMenuItem(
                    value: 'edit',
                    child: Row(
                      children: [
                        Icon(
                          Icons.edit_outlined,
                          size: DesignTokens.iconMicro,
                          color: AppTheme.accentPrimary,
                        ),
                        const SizedBox(width: AppTheme.space2),
                        Text(
                          context.l10n.edit,
                          style: TextStyle(color: AppTheme.textPrimary),
                        ),
                      ],
                    ),
                  ),
                  PopupMenuItem(
                    value: 'delete',
                    child: Row(
                      children: [
                        Icon(
                          Icons.delete_outline,
                          size: DesignTokens.iconMicro,
                          color: AppTheme.error,
                        ),
                        const SizedBox(width: AppTheme.space2),
                        Text(
                          context.l10n.delete,
                          style: TextStyle(color: AppTheme.textPrimary),
                        ),
                      ],
                    ),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }

  String _fmtDate(BuildContext context, String iso) {
    final t = DateTime.tryParse(iso);
    if (t == null) return iso;
    final l = t.toLocal();
    return MaterialLocalizations.of(context).formatCompactDate(l);
  }
}
