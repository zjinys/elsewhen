import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../bridge/api.dart' as api;
import '../bridge/rust_bridge_repository.dart';
import '../models/wiki_page.dart';
import '../theme/app_theme.dart';
import '../l10n/localization.dart';
import 'app_error_notice.dart';
import 'habit_nudge_dialog.dart';
import 'feedback_toast.dart';
import '../theme/design_tokens.dart';

/// 设置页「习惯提醒」列表的一行：习惯页 + 它当前的问候计划。
class HabitReminderEntry {
  final WikiPageMeta page;
  final api.HabitNudgeDto? plan;

  const HabitReminderEntry({required this.page, required this.plan});
}

/// 汇总所有未归档习惯页及其问候计划。
///
/// 计划本身仍按页存储（一页一条），这里只做聚合读；任何一页保存/删除后
/// `habitNudgeRevisionProvider` 变化，列表自动重查。页面标题等元数据来自
/// `listWikiPageMetas`，不额外读取正文。
final habitReminderEntriesProvider = FutureProvider<List<HabitReminderEntry>>((
  ref,
) async {
  ref.watch(knowledgeRevisionProvider);
  ref.watch(habitNudgeRevisionProvider);
  final repo = ref.watch(storageRepositoryProvider);
  if (repo is! RustBridgeRepository) return const [];

  final pages = await repo.listWikiPageMetas();
  final entries = <HabitReminderEntry>[];
  for (final page in pages) {
    if (page.kind != 'habit' || page.status != 'active') continue;
    entries.add(
      HabitReminderEntry(
        page: page,
        plan: await repo.getHabitNudgeForPage(page.slug),
      ),
    );
  }
  entries.sort(_compareEntries);
  return entries;
});

/// 运行中的排前面，其次按当天触发时间，再按标题；未设置为最后。
int _compareEntries(HabitReminderEntry a, HabitReminderEntry b) {
  final aEnabled = a.plan?.enabled ?? false;
  final bEnabled = b.plan?.enabled ?? false;
  if (aEnabled != bEnabled) return aEnabled ? -1 : 1;
  final aTime = a.plan?.localTime;
  final bTime = b.plan?.localTime;
  if (aTime != bTime) {
    if (aTime == null) return 1;
    if (bTime == null) return -1;
    return aTime.compareTo(bTime);
  }
  return a.page.title.compareTo(b.page.title);
}

/// 设置页里的集中维护区。可嵌入 `_buildSection` 的 child。
class HabitNudgeSettingsContent extends ConsumerStatefulWidget {
  const HabitNudgeSettingsContent({super.key});

  @override
  ConsumerState<HabitNudgeSettingsContent> createState() =>
      _HabitNudgeSettingsContentState();
}

class _HabitNudgeSettingsContentState
    extends ConsumerState<HabitNudgeSettingsContent> {
  /// 正在切换开关的计划 id，避免连点写出两次相反状态。
  final Set<String> _busy = {};

  @override
  Widget build(BuildContext context) {
    final entriesAsync = ref.watch(habitReminderEntriesProvider);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          context.l10n.habitReminderSettingsHelp,
          style: TextStyle(
            color: AppTheme.textSecondary,
            fontSize: 14,
            height: 1.6,
          ),
        ),
        const SizedBox(height: AppTheme.space3),
        entriesAsync.when(
          loading: () => const Padding(
            padding: EdgeInsets.symmetric(vertical: AppTheme.space4),
            child: Center(child: CircularProgressIndicator(strokeWidth: 2)),
          ),
          error: (error, stack) => Text(
            context.errorMessage(context.l10n.load, error, log: false),
            style: TextStyle(color: AppTheme.error, fontSize: 12),
          ),
          data: (entries) => _buildList(entries),
        ),
      ],
    );
  }

  Widget _buildList(List<HabitReminderEntry> entries) {
    if (entries.isEmpty) {
      return Container(
        width: double.infinity,
        padding: const EdgeInsets.all(AppTheme.space4),
        decoration: BoxDecoration(
          color: AppTheme.surface2.withValues(alpha: 0.5),
          borderRadius: BorderRadius.circular(AppTheme.radiusMedium),
          border: Border.all(color: AppTheme.surface3),
        ),
        child: Text(
          context.l10n.habitReminderEmpty,
          style: TextStyle(
            color: AppTheme.textTertiary,
            fontSize: 12,
            height: 1.6,
          ),
        ),
      );
    }

    final enabled = entries.where((e) => e.plan?.enabled == true).length;
    final paused = entries
        .where((e) => e.plan != null && e.plan!.enabled == false)
        .length;
    final unset = entries.where((e) => e.plan == null).length;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          context.l10n.habitReminderCounts(enabled, paused, unset),
          style: TextStyle(fontSize: 12, color: AppTheme.textTertiary),
        ),
        const SizedBox(height: AppTheme.space2),
        for (final entry in entries) ...[
          _buildEntry(entry),
          const SizedBox(height: AppTheme.space2),
        ],
      ],
    );
  }

  Widget _buildEntry(HabitReminderEntry entry) {
    final plan = entry.plan;
    final isBusy = plan != null && _busy.contains(plan.id);
    final status = plan == null
        ? (context.l10n.habitReminderNotSet, AppTheme.textTertiary)
        : plan.enabled
        ? (context.l10n.habitReminderActive, AppTheme.success)
        : (context.l10n.pausedGoalState, AppTheme.warning);

    return Container(
      padding: const EdgeInsets.fromLTRB(
        AppTheme.space3,
        AppTheme.space3,
        AppTheme.space2,
        AppTheme.space3,
      ),
      decoration: BoxDecoration(
        color: AppTheme.surface2.withValues(alpha: 0.45),
        borderRadius: BorderRadius.circular(AppTheme.radiusMedium),
        border: Border.all(color: AppTheme.surface3),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.center,
        children: [
          Icon(
            plan?.enabled == true
                ? Icons.notifications_active_outlined
                : Icons.notifications_none,
            size: DesignTokens.icon,
            color: plan?.enabled == true
                ? AppTheme.accentPrimary
                : AppTheme.textTertiary,
          ),
          const SizedBox(width: AppTheme.space3),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Flexible(
                      child: Text(
                        entry.page.title,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          fontSize: 14,
                          fontWeight: FontWeight.w600,
                          color: AppTheme.textPrimary,
                        ),
                      ),
                    ),
                    const SizedBox(width: AppTheme.space2),
                    Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 6,
                        vertical: 1,
                      ),
                      decoration: BoxDecoration(
                        color: status.$2.withValues(alpha: 0.12),
                        borderRadius: BorderRadius.circular(
                          AppTheme.radiusFull,
                        ),
                      ),
                      child: Text(
                        status.$1,
                        style: TextStyle(
                          fontSize: 11,
                          fontWeight: FontWeight.w600,
                          color: status.$2,
                        ),
                      ),
                    ),
                  ],
                ),
                if (plan != null) ...[
                  const SizedBox(height: 3),
                  Text(
                    plan.question,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 12,
                      color: AppTheme.textSecondary,
                    ),
                  ),
                  const SizedBox(height: 2),
                  Text(
                    _scheduleSummary(plan),
                    style: TextStyle(
                      fontSize: 11,
                      color: AppTheme.textTertiary,
                    ),
                  ),
                ] else ...[
                  const SizedBox(height: 3),
                  Text(
                    context.l10n.habitReminderUnset,
                    style: TextStyle(
                      fontSize: 12,
                      color: AppTheme.textTertiary,
                    ),
                  ),
                ],
              ],
            ),
          ),
          if (isBusy)
            const Padding(
              padding: EdgeInsets.symmetric(horizontal: 10),
              child: SizedBox(
                width: 18,
                height: 18,
                child: CircularProgressIndicator(strokeWidth: 2),
              ),
            )
          else if (plan != null)
            Switch(
              value: plan.enabled,
              activeThumbColor: AppTheme.accentPrimary,
              onChanged: (value) => _toggle(plan, value),
            ),
          TextButton(
            onPressed: isBusy ? null : () => _edit(entry),
            child: Text(
              plan == null
                  ? context.l10n.habitReminderSetup
                  : context.l10n.habitReminderAdjust,
            ),
          ),
        ],
      ),
    );
  }

  Future<void> _edit(HabitReminderEntry entry) async {
    final changed = await showHabitNudgeDialog(context, page: entry.page);
    if (changed == true && mounted) {
      ref.invalidate(habitReminderEntriesProvider);
      FeedbackToast.of(context).show(
        SnackBar(
          content: Text(context.l10n.checkinsUpdated),
          behavior: SnackBarBehavior.floating,
        ),
      );
    }
  }

  Future<void> _toggle(api.HabitNudgeDto plan, bool enabled) async {
    if (_busy.contains(plan.id)) return;
    setState(() => _busy.add(plan.id));
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.saveHabitNudge(
        api.HabitNudgeInputDto(
          pageSlug: plan.pageSlug,
          question: plan.question,
          doneLabel: plan.doneLabel,
          doneText: plan.doneText,
          missedLabel: plan.missedLabel,
          missedText: plan.missedText,
          weekdays: plan.weekdays,
          localTime: plan.localTime,
          enabled: enabled,
        ),
      );
      if (!mounted) return;
      ref.invalidate(habitReminderEntriesProvider);
      FeedbackToast.of(context).show(
        SnackBar(
          content: Text(
            enabled
                ? context.l10n.habitReminderResumed
                : context.l10n.habitReminderPaused,
          ),
          behavior: SnackBarBehavior.floating,
        ),
      );
    } catch (error) {
      if (!mounted) return;
      showAppError(context, context.l10n.save, error);
    } finally {
      if (mounted) setState(() => _busy.remove(plan.id));
    }
  }

  String _scheduleSummary(api.HabitNudgeDto plan) {
    final days = _weekdaySummary(plan.weekdays);
    return '$days ${plan.localTime} · ${plan.doneLabel}/${plan.missedLabel}';
  }

  String _weekdaySummary(int mask) {
    if (mask == 127) return context.l10n.everyDay;
    final days = [
      for (var i = 0; i < 7; i++)
        if ((mask & (1 << i)) != 0)
          context.l10n.weekdayShort((i + 1).toString()),
    ];
    return context.l10n.habitWeekSchedule(
      days.join(context.l10n.localeName == 'zh' ? '、' : ', '),
    );
  }
}
