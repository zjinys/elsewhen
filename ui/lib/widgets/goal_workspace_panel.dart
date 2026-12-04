import 'dart:convert';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../bridge/rust_bridge_repository.dart';
import '../l10n/localization.dart';
import '../models/goal.dart';
import '../models/goal_workspace.dart';
import '../providers/goal_provider.dart';
import '../providers/settings_provider.dart';
import '../theme/app_theme.dart';
import '../theme/content_font.dart';
import '../theme/design_tokens.dart';
import 'app_error_notice.dart';
import 'feedback_toast.dart';
import 'glass.dart';
import 'knowledge_page_dialog.dart';
import 'markdown_view.dart';

/// 从选入的聊天内容中猜测一个简短标题。
String suggestDeliverableTitle(String markdown) {
  for (final raw in markdown.split('\n')) {
    var line = raw.trim();
    if (line.isEmpty) continue;
    line = line.replaceFirst(RegExp(r'^#{1,6}\s*'), '');
    line = line.replaceFirst(RegExp(r'^[-*•]\s+'), '');
    line = line.replaceFirst(RegExp(r'^\d+[.)、]\s*'), '');
    line = line.replaceAll(RegExp(r'[*_`]+'), '').trim();
    if (line.isEmpty) continue;
    return line.length <= 36 ? line : '${line.substring(0, 36)}…';
  }
  return '';
}

/// 从选入的 Markdown 中提取候选待办，加入后统一为未完成。
List<String> extractChecklistCandidates(String markdown) {
  final out = <String>[];
  final seen = <String>{};
  var inFence = false;
  for (final raw in markdown.split('\n')) {
    final trimmed = raw.trim();
    if (trimmed.startsWith('```')) {
      inFence = !inFence;
      continue;
    }
    if (inFence) continue;
    String? candidate;
    final checkbox = RegExp(r'^[-*]\s+\[[ xX]\]\s+(.+)$').firstMatch(trimmed);
    if (checkbox != null) {
      candidate = checkbox.group(1);
    } else {
      final bullet = RegExp(r'^[-*•]\s+(.+)$').firstMatch(trimmed);
      if (bullet != null) {
        candidate = bullet.group(1);
      } else {
        final numbered = RegExp(r'^\d+[.)、]\s*(.+)$').firstMatch(trimmed);
        if (numbered != null) {
          candidate = numbered.group(1);
        }
      }
    }
    if (candidate == null) continue;
    final clean = candidate
        .replaceAll(RegExp(r'\*\*(.+?)\*\*'), r'$1')
        .replaceAll('`', '')
        .trim();
    if (clean.length < 2 || clean.length > 260) continue;
    if (seen.add(clean)) {
      out.add(clean);
    }
    if (out.length >= 20) break;
  }
  return out;
}

/// Both message roles use the same explicit classification and review flow.
Future<void> showGoalMessageToWorkspace(
  BuildContext context,
  WidgetRef ref, {
  required String goalId,
  required String messageId,
  required String content,
}) async {
  final kind = await showDialog<String>(
    context: context,
    builder: (ctx) => SimpleDialog(
      title: Text(ctx.l10n.goalPinToWorkspace),
      children: [
        SimpleDialogOption(
          onPressed: () => Navigator.pop(ctx, 'document'),
          child: ListTile(
            leading: const Icon(Icons.description_outlined),
            title: Text(ctx.l10n.goalDeliverablesTitle),
          ),
        ),
        SimpleDialogOption(
          onPressed: () => Navigator.pop(ctx, 'todo'),
          child: ListTile(
            leading: const Icon(Icons.checklist),
            title: Text(ctx.l10n.goalChecklistTitle),
          ),
        ),
      ],
    ),
  );
  if (!context.mounted || kind == null) return;
  if (kind == 'document') {
    await showGoalDeliverableDialog(
      context,
      ref,
      goalId: goalId,
      sourceMessageId: messageId,
      initialTitle: suggestDeliverableTitle(content),
      initialContent: content,
    );
  } else {
    await showGoalExtractChecklistDialog(
      context,
      ref,
      goalId: goalId,
      markdown: content,
    );
  }
}

/// 弹出「新建 / 编辑 / 钉选产出物」对话框（工作区与聊天面板共用）。
Future<void> showGoalDeliverableDialog(
  BuildContext context,
  WidgetRef ref, {
  required String goalId,
  GoalDeliverable? existing,
  String? initialTitle,
  String? initialContent,
  String? sourceMessageId,
}) async {
  final saved = await showDialog<bool>(
    context: context,
    builder: (_) => _GoalDeliverableDialog(
      goalId: goalId,
      existing: existing,
      initialTitle: initialTitle,
      initialContent: initialContent,
      sourceMessageId: sourceMessageId,
    ),
  );
  if (saved == true && context.mounted) {
    ref.invalidate(goalWorkspaceProvider(goalId));
  }
}

/// 弹出待办内容确认对话框。
Future<void> showGoalExtractChecklistDialog(
  BuildContext context,
  WidgetRef ref, {
  required String goalId,
  required String markdown,
}) async {
  final added = await showDialog<bool>(
    context: context,
    builder: (_) => _ExtractChecklistDialog(
      goalId: goalId,
      candidates: extractChecklistCandidates(markdown),
      initialText: markdown,
    ),
  );
  if (added == true && context.mounted) {
    ref.invalidate(goalWorkspaceProvider(goalId));
  }
}

/// 中间栏优先展示待办与文档，计划背景和参考资料按需展开。
class GoalExecutionWorkspace extends ConsumerWidget {
  const GoalExecutionWorkspace({super.key, required this.goal});

  final Goal goal;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _GoalChecklistCard(goalId: goal.id),
        const SizedBox(height: 10),
        _GoalDeliverablesCard(goalId: goal.id),
        const SizedBox(height: 10),
        ExpansionTile(
          tilePadding: const EdgeInsets.symmetric(horizontal: 12),
          title: Text(context.l10n.goalWorkspaceContext),
          children: [
            if (goal.planId != null) _GoalPlanContextCard(planId: goal.planId!),
            _GoalReferencesCard(goalId: goal.id),
          ],
        ),
      ],
    );
  }
}

/// 所属长程计划的愿景与前提假设（折叠卡片）。
class _GoalPlanContextCard extends ConsumerStatefulWidget {
  const _GoalPlanContextCard({required this.planId});

  final String planId;

  @override
  ConsumerState<_GoalPlanContextCard> createState() =>
      _GoalPlanContextCardState();
}

class _GoalPlanContextCardState extends ConsumerState<_GoalPlanContextCard> {
  bool _expanded = false;

  List<({String? kind, String text})> _parseAssumptions(String raw) {
    try {
      final decoded = jsonDecode(raw);
      if (decoded is! List) return const [];
      final list = <({String? kind, String text})>[];
      for (final item in decoded) {
        if (item is Map) {
          final text = (item['text'] ?? item['content'] ?? '')
              .toString()
              .trim();
          final kind = item['kind']?.toString().trim();
          if (text.isNotEmpty) {
            list.add((kind: kind?.isEmpty == true ? null : kind, text: text));
          }
        } else if (item is String && item.trim().isNotEmpty) {
          list.add((kind: null, text: item.trim()));
        }
      }
      return list;
    } catch (_) {
      return const [];
    }
  }

  @override
  Widget build(BuildContext context) {
    final plans =
        ref.watch(planBoardProvider).value ?? const <PlanBoardEntry>[];
    PlanBoardEntry? match;
    for (final entry in plans) {
      if (entry.plan.id == widget.planId) {
        match = entry;
        break;
      }
    }
    if (match == null) return const SizedBox.shrink();
    final vision = match.plan.vision.trim();
    final assumptions = _parseAssumptions(match.plan.assumptions);
    if (vision.isEmpty && assumptions.isEmpty) return const SizedBox.shrink();

    return Container(
      margin: const EdgeInsets.only(bottom: 10),
      decoration: BoxDecoration(
        color: AppTheme.surface1,
        border: Border.all(color: AppTheme.surface3),
        borderRadius: BorderRadius.circular(AppTheme.radiusMedium),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          InkWell(
            onTap: () => setState(() => _expanded = !_expanded),
            borderRadius: BorderRadius.circular(AppTheme.radiusMedium),
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 9),
              child: Row(
                children: [
                  Icon(
                    Icons.route_outlined,
                    size: 15,
                    color: AppTheme.accentPrimary,
                  ),
                  const SizedBox(width: 6),
                  Expanded(
                    child: Text(
                      context.l10n.goalPlanContextTitle,
                      style: TextStyle(
                        fontSize: TypographyTokens.secondary,
                        fontWeight: FontWeight.w600,
                        color: AppTheme.textPrimary,
                      ),
                    ),
                  ),
                  if (assumptions.isNotEmpty)
                    Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 6,
                        vertical: 1.5,
                      ),
                      decoration: BoxDecoration(
                        color: AppTheme.surface3,
                        borderRadius: BorderRadius.circular(4),
                      ),
                      child: Text(
                        '${assumptions.length}',
                        style: TextStyle(
                          fontSize: TypographyTokens.micro,
                          color: AppTheme.textSecondary,
                        ),
                      ),
                    ),
                  const SizedBox(width: 4),
                  Icon(
                    _expanded ? Icons.expand_less : Icons.expand_more,
                    size: 16,
                    color: AppTheme.textTertiary,
                  ),
                ],
              ),
            ),
          ),
          if (_expanded)
            Padding(
              padding: const EdgeInsets.fromLTRB(12, 0, 12, 10),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  if (vision.isNotEmpty) ...[
                    Text(
                      vision,
                      style: TextStyle(
                        fontSize: TypographyTokens.secondary,
                        height: 1.45,
                        color: AppTheme.textSecondary,
                      ),
                    ),
                    if (assumptions.isNotEmpty) const SizedBox(height: 8),
                  ],
                  for (final a in assumptions)
                    Padding(
                      padding: const EdgeInsets.only(bottom: 4),
                      child: Row(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          if (a.kind != null) ...[
                            Container(
                              margin: const EdgeInsets.only(top: 1, right: 6),
                              padding: const EdgeInsets.symmetric(
                                horizontal: 5,
                                vertical: 1,
                              ),
                              decoration: BoxDecoration(
                                color: AppTheme.surface2,
                                borderRadius: BorderRadius.circular(4),
                              ),
                              child: Text(
                                a.kind!,
                                style: TextStyle(
                                  fontSize: TypographyTokens.micro,
                                  color: AppTheme.textTertiary,
                                ),
                              ),
                            ),
                          ] else
                            Padding(
                              padding: const EdgeInsets.only(right: 6),
                              child: Text(
                                '·',
                                style: TextStyle(
                                  fontSize: TypographyTokens.secondary,
                                  color: AppTheme.textTertiary,
                                ),
                              ),
                            ),
                          Expanded(
                            child: Text(
                              a.text,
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
              ),
            ),
        ],
      ),
    );
  }
}

/// 本步执行清单：快添、勾选、编辑、删除。
class _GoalChecklistCard extends ConsumerStatefulWidget {
  const _GoalChecklistCard({required this.goalId});

  final String goalId;

  @override
  ConsumerState<_GoalChecklistCard> createState() => _GoalChecklistCardState();
}

class _GoalChecklistCardState extends ConsumerState<_GoalChecklistCard> {
  final _addController = TextEditingController();
  bool _submitting = false;

  @override
  void dispose() {
    _addController.dispose();
    super.dispose();
  }

  Future<void> _add() async {
    final text = _addController.text.trim();
    if (text.isEmpty || _submitting) return;
    setState(() => _submitting = true);
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.addGoalChecklistItems(widget.goalId, [text]);
      if (!mounted) return;
      _addController.clear();
      ref.invalidate(goalWorkspaceProvider(widget.goalId));
    } catch (e) {
      if (mounted) showAppError(context, context.l10n.save, e);
    } finally {
      if (mounted) setState(() => _submitting = false);
    }
  }

  Future<void> _toggle(GoalChecklistItem item) async {
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.toggleGoalChecklistItem(widget.goalId, item.id, !item.done);
      if (mounted) ref.invalidate(goalWorkspaceProvider(widget.goalId));
    } catch (e) {
      if (mounted) showAppError(context, context.l10n.save, e);
    }
  }

  Future<void> _edit(GoalChecklistItem item) async {
    final controller = TextEditingController(text: item.text);
    final updated = await showDialog<String>(
      context: context,
      builder: (dialogContext) => AlertDialog(
        title: Text(context.l10n.goalChecklistEditTitle),
        content: TextField(
          controller: controller,
          autofocus: true,
          maxLines: 3,
          minLines: 1,
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(dialogContext).pop(),
            child: Text(context.l10n.cancel),
          ),
          FilledButton(
            onPressed: () =>
                Navigator.of(dialogContext).pop(controller.text.trim()),
            child: Text(context.l10n.save),
          ),
        ],
      ),
    );
    controller.dispose();
    if (updated == null || updated.isEmpty || updated == item.text) return;
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.updateGoalChecklistItem(widget.goalId, item.id, updated);
      if (mounted) ref.invalidate(goalWorkspaceProvider(widget.goalId));
    } catch (e) {
      if (mounted) showAppError(context, context.l10n.save, e);
    }
  }

  Future<void> _delete(GoalChecklistItem item) async {
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.deleteGoalChecklistItem(widget.goalId, item.id);
      if (mounted) ref.invalidate(goalWorkspaceProvider(widget.goalId));
    } catch (e) {
      if (mounted) showAppError(context, context.l10n.delete, e);
    }
  }

  @override
  Widget build(BuildContext context) {
    final asyncWs = ref.watch(goalWorkspaceProvider(widget.goalId));
    final items = asyncWs.value?.checklist ?? const <GoalChecklistItem>[];
    final done = items.where((i) => i.done).length;
    final allDone = items.isNotEmpty && done == items.length;

    return _WorkspaceCardShell(
      icon: Icons.checklist_rounded,
      title: context.l10n.goalChecklistTitle,
      badge: items.isEmpty
          ? null
          : _CountBadge(
              label: '$done/${items.length}',
              accentColor: allDone ? AppTheme.success : null,
            ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: TextField(
                  controller: _addController,
                  enabled: !_submitting,
                  textInputAction: TextInputAction.done,
                  onSubmitted: (_) => _add(),
                  style: TextStyle(
                    fontSize: TypographyTokens.secondary,
                    color: AppTheme.textPrimary,
                  ),
                  decoration: InputDecoration(
                    hintText: context.l10n.goalChecklistAddHint,
                    hintStyle: TextStyle(
                      fontSize: TypographyTokens.secondary,
                      color: AppTheme.textTertiary,
                    ),
                    isDense: true,
                    contentPadding: const EdgeInsets.symmetric(
                      horizontal: 10,
                      vertical: 8,
                    ),
                  ),
                ),
              ),
              const SizedBox(width: 6),
              IconButton.filledTonal(
                tooltip: context.l10n.add,
                onPressed: _submitting ? null : _add,
                icon: const Icon(Icons.add, size: 16),
                visualDensity: VisualDensity.compact,
                constraints: const BoxConstraints(minWidth: 32, minHeight: 32),
              ),
            ],
          ),
          const SizedBox(height: 8),
          if (asyncWs.isLoading && asyncWs.value == null)
            const Padding(
              padding: EdgeInsets.symmetric(vertical: 8),
              child: Center(child: CircularProgressIndicator(strokeWidth: 2)),
            )
          else if (items.isEmpty)
            const SizedBox.shrink()
          else
            for (final item in items)
              Padding(
                padding: const EdgeInsets.only(bottom: 4),
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    SizedBox(
                      width: 24,
                      height: 24,
                      child: Checkbox(
                        value: item.done,
                        onChanged: (_) => _toggle(item),
                        visualDensity: VisualDensity.compact,
                        materialTapTargetSize: MaterialTapTargetSize.shrinkWrap,
                      ),
                    ),
                    const SizedBox(width: 6),
                    Expanded(
                      child: InkWell(
                        onTap: () => _toggle(item),
                        borderRadius: BorderRadius.circular(4),
                        child: Padding(
                          padding: const EdgeInsets.symmetric(vertical: 3),
                          child: Text(
                            item.text,
                            style: TextStyle(
                              fontSize: TypographyTokens.secondary,
                              height: 1.4,
                              color: item.done
                                  ? AppTheme.textTertiary
                                  : AppTheme.textPrimary,
                              decoration: item.done
                                  ? TextDecoration.lineThrough
                                  : TextDecoration.none,
                            ),
                          ),
                        ),
                      ),
                    ),
                    IconButton(
                      tooltip: context.l10n.edit,
                      onPressed: () => _edit(item),
                      icon: Icon(
                        Icons.edit_outlined,
                        size: 14,
                        color: AppTheme.textTertiary,
                      ),
                      visualDensity: VisualDensity.compact,
                      padding: EdgeInsets.zero,
                      constraints: const BoxConstraints(
                        minWidth: 24,
                        minHeight: 24,
                      ),
                    ),
                    IconButton(
                      tooltip: context.l10n.delete,
                      onPressed: () => _delete(item),
                      icon: Icon(
                        Icons.close,
                        size: 14,
                        color: AppTheme.textTertiary,
                      ),
                      visualDensity: VisualDensity.compact,
                      padding: EdgeInsets.zero,
                      constraints: const BoxConstraints(
                        minWidth: 24,
                        minHeight: 24,
                      ),
                    ),
                  ],
                ),
              ),
        ],
      ),
    );
  }
}

/// 沉淀产出物与草稿区：文案、SOP、提示词等可随时复制与编辑。
class _GoalDeliverablesCard extends ConsumerStatefulWidget {
  const _GoalDeliverablesCard({required this.goalId});

  final String goalId;

  @override
  ConsumerState<_GoalDeliverablesCard> createState() =>
      _GoalDeliverablesCardState();
}

class _GoalDeliverablesCardState extends ConsumerState<_GoalDeliverablesCard> {
  Future<void> _read(GoalDeliverable item) async {
    final edit = await showDialog<bool>(
      context: context,
      builder: (_) =>
          _GoalDocumentReader(item: item, onCopy: () => _copy(item)),
    );
    if (edit == true && mounted) {
      await showGoalDeliverableDialog(
        context,
        ref,
        goalId: widget.goalId,
        existing: item,
      );
    }
  }

  Future<void> _copy(GoalDeliverable item) async {
    await Clipboard.setData(ClipboardData(text: item.content));
    if (!mounted) return;
    FeedbackToast.of(context).show(
      SnackBar(
        content: Text(context.l10n.goalDeliverableCopied),
        duration: const Duration(seconds: 2),
        behavior: SnackBarBehavior.floating,
      ),
    );
  }

  Future<void> _delete(GoalDeliverable item) async {
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.deleteGoalDeliverable(widget.goalId, item.id);
      if (mounted) ref.invalidate(goalWorkspaceProvider(widget.goalId));
    } catch (e) {
      if (mounted) showAppError(context, context.l10n.delete, e);
    }
  }

  @override
  Widget build(BuildContext context) {
    final asyncWs = ref.watch(goalWorkspaceProvider(widget.goalId));
    final items = asyncWs.value?.deliverables ?? const <GoalDeliverable>[];

    return _WorkspaceCardShell(
      icon: Icons.push_pin_outlined,
      title: context.l10n.goalDeliverablesTitle,
      badge: items.isEmpty ? null : _CountBadge(label: '${items.length}'),
      trailing: TextButton.icon(
        onPressed: () =>
            showGoalDeliverableDialog(context, ref, goalId: widget.goalId),
        icon: const Icon(Icons.add, size: 14),
        label: Text(
          context.l10n.goalDeliverablesAdd,
          style: const TextStyle(fontSize: TypographyTokens.micro),
        ),
        style: TextButton.styleFrom(
          visualDensity: VisualDensity.compact,
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
          minimumSize: const Size(0, 26),
        ),
      ),
      child: items.isEmpty
          ? const SizedBox.shrink()
          : Column(
              children: [
                for (final item in items)
                  _DeliverableTile(
                    item: item,
                    onOpen: () => _read(item),
                    onCopy: () => _copy(item),
                    onEdit: () => showGoalDeliverableDialog(
                      context,
                      ref,
                      goalId: widget.goalId,
                      existing: item,
                    ),
                    onDelete: () => _delete(item),
                  ),
              ],
            ),
    );
  }
}

/// 紧凑文档卡片只显示标题与两行预览，长文在独立阅读弹窗中显示。
class _DeliverableTile extends StatelessWidget {
  const _DeliverableTile({
    required this.item,
    required this.onOpen,
    required this.onCopy,
    required this.onEdit,
    required this.onDelete,
  });

  final GoalDeliverable item;
  final VoidCallback onOpen;
  final VoidCallback onCopy;
  final VoidCallback onEdit;
  final VoidCallback onDelete;

  @override
  Widget build(BuildContext context) {
    final radius = BorderRadius.circular(AppTheme.radiusSmall);
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Material(
        color: AppTheme.surface2,
        shape: RoundedRectangleBorder(
          borderRadius: radius,
          side: BorderSide(color: AppTheme.surface3),
        ),
        child: InkWell(
          key: ValueKey('goal-document-${item.id}'),
          borderRadius: radius,
          onTap: onOpen,
          child: Padding(
            padding: const EdgeInsets.fromLTRB(10, 8, 8, 8),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Icon(
                      Icons.description_outlined,
                      size: 16,
                      color: AppTheme.textTertiary,
                    ),
                    const SizedBox(width: 6),
                    Expanded(
                      child: Text(
                        item.title,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          fontSize: TypographyTokens.secondary,
                          fontWeight: FontWeight.w600,
                          color: AppTheme.textPrimary,
                        ),
                      ),
                    ),
                    IconButton(
                      tooltip: context.l10n.copy,
                      onPressed: onCopy,
                      icon: Icon(
                        Icons.copy_rounded,
                        size: 14,
                        color: AppTheme.accentPrimary,
                      ),
                      visualDensity: VisualDensity.compact,
                      padding: EdgeInsets.zero,
                      constraints: const BoxConstraints(
                        minWidth: 26,
                        minHeight: 24,
                      ),
                    ),
                    IconButton(
                      tooltip: context.l10n.edit,
                      onPressed: onEdit,
                      icon: Icon(
                        Icons.edit_outlined,
                        size: 14,
                        color: AppTheme.textTertiary,
                      ),
                      visualDensity: VisualDensity.compact,
                      padding: EdgeInsets.zero,
                      constraints: const BoxConstraints(
                        minWidth: 26,
                        minHeight: 24,
                      ),
                    ),
                    IconButton(
                      tooltip: context.l10n.delete,
                      onPressed: onDelete,
                      icon: Icon(
                        Icons.delete_outline,
                        size: 14,
                        color: AppTheme.textTertiary,
                      ),
                      visualDensity: VisualDensity.compact,
                      padding: EdgeInsets.zero,
                      constraints: const BoxConstraints(
                        minWidth: 26,
                        minHeight: 24,
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 4),
                Text(
                  item.content.replaceAll(RegExp(r'\s+'), ' ').trim(),
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    fontSize: TypographyTokens.micro,
                    height: 1.45,
                    color: AppTheme.textSecondary,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// 复用知识页预览的弹窗、内容字体与 Markdown 选择；标题操作固定在滚动区外。
class _GoalDocumentReader extends ConsumerWidget {
  const _GoalDocumentReader({required this.item, required this.onCopy});

  final GoalDeliverable item;
  final VoidCallback onCopy;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final fontSize = ref.watch(
      settingsProvider.select((s) => s.contentFontSize),
    );
    final lineHeight = ref.watch(
      settingsProvider.select((s) => s.contentLineHeight),
    );
    return GlassDialog(
      key: const ValueKey('goal-document-reader'),
      maxWidth: 720,
      title: Row(
        children: [
          Expanded(
            child: Text(
              item.title,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
            ),
          ),
          IconButton(
            tooltip: context.l10n.copy,
            icon: const Icon(Icons.copy_rounded, size: 18),
            onPressed: onCopy,
          ),
          IconButton(
            tooltip: context.l10n.edit,
            icon: const Icon(Icons.edit_outlined, size: 18),
            onPressed: () => Navigator.of(context).pop(true),
          ),
          IconButton(
            tooltip: context.l10n.close,
            icon: const Icon(Icons.close, size: 18),
            onPressed: () => Navigator.of(context).pop(),
          ),
        ],
      ),
      content: ContentFontScope(
        child: SelectionArea(
          child: MarkdownView(
            markdown: item.content,
            baseStyle: TextStyle(
              fontSize: fontSize,
              height: lineHeight,
              color: AppTheme.textPrimary,
            ),
          ),
        ),
      ),
    );
  }
}

/// 关联参考资料（复用 goal_grounding 后端，最多 3 篇知识页）。
class _GoalReferencesCard extends ConsumerWidget {
  const _GoalReferencesCard({required this.goalId});

  final String goalId;

  Future<void> _unlink(
    BuildContext context,
    WidgetRef ref,
    GoalReferencesData data,
    GoalReference target,
  ) async {
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final remaining = data.pages
          .where((p) => p.id != target.id)
          .map((p) => p.id)
          .toList();
      await repo.saveGoalReferences(
        goalId: goalId,
        pageIds: remaining,
        expectedUpdatedAt: data.updatedAt,
      );
      ref.invalidate(goalReferencesProvider(goalId));
    } catch (e) {
      if (context.mounted) showAppError(context, context.l10n.save, e);
    }
  }

  Future<void> _pickAndLink(
    BuildContext context,
    WidgetRef ref,
    GoalReferencesData data,
  ) async {
    if (data.pages.length >= 3) {
      FeedbackToast.of(context).show(
        SnackBar(
          content: Text(context.l10n.goalReferencesMaxReached),
          behavior: SnackBarBehavior.floating,
        ),
      );
      return;
    }
    final picked = await showDialog<GoalReference>(
      context: context,
      builder: (_) => _GoalReferencePickerDialog(
        excludedIds: data.pages.map((p) => p.id).toSet(),
      ),
    );
    if (picked == null || !context.mounted) return;
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.saveGoalReferences(
        goalId: goalId,
        pageIds: [...data.pages.map((p) => p.id), picked.id],
        expectedUpdatedAt: data.updatedAt,
      );
      ref.invalidate(goalReferencesProvider(goalId));
    } catch (e) {
      if (context.mounted) showAppError(context, context.l10n.save, e);
    }
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final asyncRefs = ref.watch(goalReferencesProvider(goalId));
    final data = asyncRefs.value ?? const GoalReferencesData();

    return _WorkspaceCardShell(
      icon: Icons.menu_book_outlined,
      title: context.l10n.goalReferencesTitle,
      badge: _CountBadge(label: '${data.pages.length}/3'),
      trailing: TextButton.icon(
        onPressed: () => _pickAndLink(context, ref, data),
        icon: const Icon(Icons.add_link, size: 14),
        label: Text(
          context.l10n.goalReferencesAdd,
          style: const TextStyle(fontSize: TypographyTokens.micro),
        ),
        style: TextButton.styleFrom(
          visualDensity: VisualDensity.compact,
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
          minimumSize: const Size(0, 26),
        ),
      ),
      child: data.pages.isEmpty
          ? const SizedBox.shrink()
          : Column(
              children: [
                for (final page in data.pages)
                  Padding(
                    padding: const EdgeInsets.only(bottom: 6),
                    child: InkWell(
                      onTap: () => KnowledgePageDialog.show(
                        context,
                        slug: page.slug,
                        fallbackTitle: page.title,
                      ),
                      borderRadius: BorderRadius.circular(AppTheme.radiusSmall),
                      child: Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 10,
                          vertical: 7,
                        ),
                        decoration: BoxDecoration(
                          color: AppTheme.surface2,
                          borderRadius: BorderRadius.circular(
                            AppTheme.radiusSmall,
                          ),
                          border: Border.all(color: AppTheme.surface3),
                        ),
                        child: Row(
                          children: [
                            Icon(
                              Icons.article_outlined,
                              size: 14,
                              color: AppTheme.accentPrimary,
                            ),
                            const SizedBox(width: 8),
                            Expanded(
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Text(
                                    page.title,
                                    maxLines: 1,
                                    overflow: TextOverflow.ellipsis,
                                    style: TextStyle(
                                      fontSize: TypographyTokens.secondary,
                                      fontWeight: FontWeight.w600,
                                      color: AppTheme.textPrimary,
                                    ),
                                  ),
                                  if (page.summary.trim().isNotEmpty)
                                    Text(
                                      page.summary.trim(),
                                      maxLines: 1,
                                      overflow: TextOverflow.ellipsis,
                                      style: TextStyle(
                                        fontSize: TypographyTokens.micro,
                                        color: AppTheme.textTertiary,
                                      ),
                                    ),
                                ],
                              ),
                            ),
                            IconButton(
                              tooltip: context.l10n.delete,
                              onPressed: () =>
                                  _unlink(context, ref, data, page),
                              icon: Icon(
                                Icons.close,
                                size: 14,
                                color: AppTheme.textTertiary,
                              ),
                              visualDensity: VisualDensity.compact,
                              padding: EdgeInsets.zero,
                              constraints: const BoxConstraints(
                                minWidth: 24,
                                minHeight: 24,
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ),
              ],
            ),
    );
  }
}

/// 工作室模式中间栏：关于我（规划档案 profile/me）编辑卡。
class GoalPlanningProfileCard extends ConsumerWidget {
  const GoalPlanningProfileCard({super.key});

  Future<void> _edit(
    BuildContext context,
    WidgetRef ref,
    PlanningProfile current,
  ) async {
    final saved = await showDialog<bool>(
      context: context,
      builder: (_) => _PlanningProfileDialog(profile: current),
    );
    if (saved == true && context.mounted) {
      ref.invalidate(planningProfileProvider);
      FeedbackToast.of(context).show(
        SnackBar(
          content: Text(context.l10n.goalProfileSaved),
          behavior: SnackBarBehavior.floating,
        ),
      );
    }
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final profileAsync = ref.watch(planningProfileProvider);
    final profile = profileAsync.value ?? const PlanningProfile();

    final rows = <(String, String)>[
      (context.l10n.goalProfileSkills, profile.skills),
      (context.l10n.goalProfileResources, profile.resources),
      (context.l10n.goalProfileLimits, profile.limits),
      (context.l10n.goalProfilePreferences, profile.preferences),
    ];

    return _WorkspaceCardShell(
      icon: Icons.person_outline,
      title: context.l10n.goalProfileTitle,
      trailing: TextButton.icon(
        onPressed: () => _edit(context, ref, profile),
        icon: const Icon(Icons.edit_outlined, size: 14),
        label: Text(
          context.l10n.edit,
          style: const TextStyle(fontSize: TypographyTokens.micro),
        ),
        style: TextButton.styleFrom(
          visualDensity: VisualDensity.compact,
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
          minimumSize: const Size(0, 26),
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            context.l10n.goalProfileHelp,
            style: TextStyle(
              fontSize: TypographyTokens.micro,
              height: 1.45,
              color: AppTheme.textTertiary,
            ),
          ),
          const SizedBox(height: 8),
          for (final (label, value) in rows)
            Padding(
              padding: const EdgeInsets.only(bottom: 6),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  SizedBox(
                    width: 96,
                    child: Text(
                      label,
                      style: TextStyle(
                        fontSize: TypographyTokens.micro,
                        fontWeight: FontWeight.w600,
                        color: AppTheme.textSecondary,
                      ),
                    ),
                  ),
                  Expanded(
                    child: Text(
                      value.trim().isEmpty ? '—' : value.trim(),
                      maxLines: 3,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        fontSize: TypographyTokens.secondary,
                        height: 1.4,
                        color: value.trim().isEmpty
                            ? AppTheme.textTertiary
                            : AppTheme.textPrimary,
                      ),
                    ),
                  ),
                ],
              ),
            ),
        ],
      ),
    );
  }
}

class _WorkspaceCardShell extends StatelessWidget {
  const _WorkspaceCardShell({
    required this.icon,
    required this.title,
    required this.child,
    this.badge,
    this.trailing,
  });

  final IconData icon;
  final String title;
  final Widget? badge;
  final Widget? trailing;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.fromLTRB(12, 10, 12, 12),
      decoration: BoxDecoration(
        color: AppTheme.surface1,
        border: Border.all(color: AppTheme.surface3),
        borderRadius: BorderRadius.circular(AppTheme.radiusMedium),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(icon, size: 15, color: AppTheme.accentPrimary),
              const SizedBox(width: 6),
              Text(
                title,
                style: TextStyle(
                  fontSize: TypographyTokens.secondary,
                  fontWeight: FontWeight.w600,
                  color: AppTheme.textPrimary,
                ),
              ),
              if (badge != null) ...[const SizedBox(width: 6), badge!],
              const Spacer(),
              ?trailing,
            ],
          ),
          const SizedBox(height: 8),
          child,
        ],
      ),
    );
  }
}

class _CountBadge extends StatelessWidget {
  const _CountBadge({required this.label, this.accentColor});

  final String label;
  final Color? accentColor;

  @override
  Widget build(BuildContext context) {
    final fg = accentColor ?? AppTheme.textSecondary;
    final bg = accentColor != null
        ? accentColor!.withValues(alpha: 0.14)
        : AppTheme.surface3;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 1.5),
      decoration: BoxDecoration(
        color: bg,
        borderRadius: BorderRadius.circular(4),
      ),
      child: Text(
        label,
        style: TextStyle(
          fontSize: TypographyTokens.micro,
          fontWeight: FontWeight.w600,
          color: fg,
        ),
      ),
    );
  }
}

class _GoalDeliverableDialog extends ConsumerStatefulWidget {
  const _GoalDeliverableDialog({
    required this.goalId,
    this.existing,
    this.initialTitle,
    this.initialContent,
    this.sourceMessageId,
  });

  final String goalId;
  final GoalDeliverable? existing;
  final String? initialTitle;
  final String? initialContent;
  final String? sourceMessageId;

  @override
  ConsumerState<_GoalDeliverableDialog> createState() =>
      _GoalDeliverableDialogState();
}

class _GoalDeliverableDialogState
    extends ConsumerState<_GoalDeliverableDialog> {
  late final TextEditingController _titleController = TextEditingController(
    text: widget.existing?.title ?? widget.initialTitle ?? '',
  );
  late final TextEditingController _contentController = TextEditingController(
    text: widget.existing?.content ?? widget.initialContent ?? '',
  );
  bool _saving = false;

  @override
  void dispose() {
    _titleController.dispose();
    _contentController.dispose();
    super.dispose();
  }

  Future<void> _save() async {
    final title = _titleController.text.trim();
    final content = _contentController.text.trim();
    if (title.isEmpty || content.isEmpty || _saving) return;
    setState(() => _saving = true);
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.saveGoalDeliverable(
        goalId: widget.goalId,
        deliverableId: widget.existing?.id,
        title: title,
        content: content,
        sourceMessageId: widget.sourceMessageId,
      );
      if (!mounted) return;
      Navigator.of(context).pop(true);
    } catch (e) {
      if (!mounted) return;
      setState(() => _saving = false);
      showAppError(context, context.l10n.save, e);
    }
  }

  @override
  Widget build(BuildContext context) {
    final isEdit = widget.existing != null;
    return AlertDialog(
      title: Text(
        isEdit
            ? context.l10n.goalDeliverableEditTitle
            : context.l10n.goalDeliverableCreateTitle,
      ),
      content: SizedBox(
        width: 520,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            TextField(
              controller: _titleController,
              enabled: !_saving,
              autofocus: _titleController.text.isEmpty,
              decoration: InputDecoration(
                labelText: context.l10n.goalDeliverableTitleHint,
              ),
            ),
            const SizedBox(height: 12),
            TextField(
              controller: _contentController,
              enabled: !_saving,
              minLines: 6,
              maxLines: 14,
              decoration: InputDecoration(
                labelText: context.l10n.goalDeliverableContentHint,
                alignLabelWithHint: true,
              ),
            ),
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: _saving ? null : () => Navigator.of(context).pop(false),
          child: Text(context.l10n.cancel),
        ),
        FilledButton(
          onPressed: _saving ? null : _save,
          child: Text(context.l10n.save),
        ),
      ],
    );
  }
}

class _ExtractChecklistDialog extends ConsumerStatefulWidget {
  const _ExtractChecklistDialog({
    required this.goalId,
    required this.candidates,
    required this.initialText,
  });

  final String goalId;
  final List<String> candidates;
  final String initialText;

  @override
  ConsumerState<_ExtractChecklistDialog> createState() =>
      _ExtractChecklistDialogState();
}

class _ExtractChecklistDialogState
    extends ConsumerState<_ExtractChecklistDialog> {
  late final List<String> _items = List<String>.from(widget.candidates);
  late final Set<int> _selected = Set<int>.from(
    List.generate(widget.candidates.length, (i) => i),
  );
  late final _manualController = TextEditingController(
    text: widget.candidates.isEmpty ? widget.initialText : '',
  );
  bool _saving = false;

  @override
  void dispose() {
    _manualController.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    if (_saving) return;
    final picked = <String>[
      for (var i = 0; i < _items.length; i++)
        if (_selected.contains(i)) _items[i],
    ];
    final extra = _manualController.text.trim();
    if (extra.isNotEmpty) {
      for (final line in extra.split('\n')) {
        final t = line.trim();
        if (t.isNotEmpty) picked.add(t);
      }
    }
    if (picked.isEmpty) return;
    setState(() => _saving = true);
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.addGoalChecklistItems(widget.goalId, picked);
      if (!mounted) return;
      Navigator.of(context).pop(true);
    } catch (e) {
      if (!mounted) return;
      setState(() => _saving = false);
      showAppError(context, context.l10n.save, e);
    }
  }

  @override
  Widget build(BuildContext context) {
    final totalSelected =
        _selected.length +
        _manualController.text
            .split('\n')
            .where((l) => l.trim().isNotEmpty)
            .length;
    return AlertDialog(
      title: Text(context.l10n.goalExtractChecklistTitle),
      content: SizedBox(
        width: 480,
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                _items.isEmpty
                    ? context.l10n.goalExtractChecklistEmpty
                    : context.l10n.goalExtractChecklistHint,
                style: TextStyle(
                  fontSize: TypographyTokens.secondary,
                  color: AppTheme.textSecondary,
                ),
              ),
              const SizedBox(height: 8),
              for (var i = 0; i < _items.length; i++)
                CheckboxListTile(
                  dense: true,
                  contentPadding: EdgeInsets.zero,
                  controlAffinity: ListTileControlAffinity.leading,
                  value: _selected.contains(i),
                  onChanged: _saving
                      ? null
                      : (v) => setState(() {
                          if (v == true) {
                            _selected.add(i);
                          } else {
                            _selected.remove(i);
                          }
                        }),
                  title: Text(
                    _items[i],
                    style: TextStyle(fontSize: TypographyTokens.secondary),
                  ),
                ),
              const SizedBox(height: 8),
              TextField(
                controller: _manualController,
                enabled: !_saving,
                minLines: _items.isEmpty ? 3 : 1,
                maxLines: 5,
                onChanged: (_) => setState(() {}),
                decoration: InputDecoration(
                  hintText: context.l10n.goalChecklistAddHint,
                ),
              ),
            ],
          ),
        ),
      ),
      actions: [
        TextButton(
          onPressed: _saving ? null : () => Navigator.of(context).pop(false),
          child: Text(context.l10n.cancel),
        ),
        FilledButton(
          onPressed: _saving || totalSelected == 0 ? null : _submit,
          child: Text(context.l10n.goalExtractAddCount(totalSelected)),
        ),
      ],
    );
  }
}

class _GoalReferencePickerDialog extends ConsumerStatefulWidget {
  const _GoalReferencePickerDialog({required this.excludedIds});

  final Set<String> excludedIds;

  @override
  ConsumerState<_GoalReferencePickerDialog> createState() =>
      _GoalReferencePickerDialogState();
}

class _GoalReferencePickerDialogState
    extends ConsumerState<_GoalReferencePickerDialog> {
  final _queryController = TextEditingController();
  List<GoalReference> _results = const [];
  bool _loading = true;

  @override
  void initState() {
    super.initState();
    _search('');
  }

  @override
  void dispose() {
    _queryController.dispose();
    super.dispose();
  }

  Future<void> _search(String query) async {
    setState(() => _loading = true);
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final hits = await repo.findGoalReferences(query);
      if (!mounted) return;
      setState(() {
        _results = hits
            .where((h) => !widget.excludedIds.contains(h.id))
            .toList();
        _loading = false;
      });
    } catch (_) {
      if (mounted) setState(() => _loading = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      title: Text(context.l10n.goalReferencesAdd),
      content: SizedBox(
        width: 460,
        height: 360,
        child: Column(
          children: [
            TextField(
              controller: _queryController,
              autofocus: true,
              onChanged: _search,
              decoration: InputDecoration(
                hintText: context.l10n.goalReferencesSearchHint,
                prefixIcon: const Icon(Icons.search, size: 18),
              ),
            ),
            const SizedBox(height: 10),
            Expanded(
              child: _loading
                  ? const Center(child: CircularProgressIndicator())
                  : _results.isEmpty
                  ? Center(
                      child: Text(
                        context.l10n.goalReferencesNoMatch,
                        style: TextStyle(color: AppTheme.textTertiary),
                      ),
                    )
                  : ListView.builder(
                      itemCount: _results.length,
                      itemBuilder: (_, i) {
                        final item = _results[i];
                        return ListTile(
                          dense: true,
                          title: Text(
                            item.title,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                          ),
                          subtitle: item.summary.trim().isEmpty
                              ? null
                              : Text(
                                  item.summary.trim(),
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                ),
                          onTap: () => Navigator.of(context).pop(item),
                        );
                      },
                    ),
            ),
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: Text(context.l10n.cancel),
        ),
      ],
    );
  }
}

class _PlanningProfileDialog extends ConsumerStatefulWidget {
  const _PlanningProfileDialog({required this.profile});

  final PlanningProfile profile;

  @override
  ConsumerState<_PlanningProfileDialog> createState() =>
      _PlanningProfileDialogState();
}

class _PlanningProfileDialogState
    extends ConsumerState<_PlanningProfileDialog> {
  late final _skills = TextEditingController(text: widget.profile.skills);
  late final _resources = TextEditingController(text: widget.profile.resources);
  late final _limits = TextEditingController(text: widget.profile.limits);
  late final _preferences = TextEditingController(
    text: widget.profile.preferences,
  );
  bool _saving = false;

  @override
  void dispose() {
    _skills.dispose();
    _resources.dispose();
    _limits.dispose();
    _preferences.dispose();
    super.dispose();
  }

  Future<void> _save() async {
    if (_saving) return;
    setState(() => _saving = true);
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.savePlanningProfile(
        PlanningProfile(
          skills: _skills.text.trim(),
          resources: _resources.text.trim(),
          limits: _limits.text.trim(),
          preferences: _preferences.text.trim(),
          updatedAt: widget.profile.updatedAt,
        ),
      );
      if (!mounted) return;
      Navigator.of(context).pop(true);
    } catch (e) {
      if (!mounted) return;
      setState(() => _saving = false);
      showAppError(context, context.l10n.save, e);
    }
  }

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      title: Text(context.l10n.goalProfileTitle),
      content: SizedBox(
        width: 500,
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              TextField(
                controller: _skills,
                enabled: !_saving,
                minLines: 2,
                maxLines: 4,
                decoration: InputDecoration(
                  labelText: context.l10n.goalProfileSkills,
                ),
              ),
              const SizedBox(height: 10),
              TextField(
                controller: _resources,
                enabled: !_saving,
                minLines: 2,
                maxLines: 4,
                decoration: InputDecoration(
                  labelText: context.l10n.goalProfileResources,
                ),
              ),
              const SizedBox(height: 10),
              TextField(
                controller: _limits,
                enabled: !_saving,
                minLines: 2,
                maxLines: 4,
                decoration: InputDecoration(
                  labelText: context.l10n.goalProfileLimits,
                ),
              ),
              const SizedBox(height: 10),
              TextField(
                controller: _preferences,
                enabled: !_saving,
                minLines: 2,
                maxLines: 4,
                decoration: InputDecoration(
                  labelText: context.l10n.goalProfilePreferences,
                ),
              ),
            ],
          ),
        ),
      ),
      actions: [
        TextButton(
          onPressed: _saving ? null : () => Navigator.of(context).pop(false),
          child: Text(context.l10n.cancel),
        ),
        FilledButton(
          onPressed: _saving ? null : _save,
          child: Text(context.l10n.save),
        ),
      ],
    );
  }
}
