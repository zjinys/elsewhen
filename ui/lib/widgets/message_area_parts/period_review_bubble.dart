part of '../message_area.dart';

/// 主对话里的目标对齐周期回顾卡（`kind = 'period_review'`）。
/// 正文自含 `period-review-v1\n{...JSON...}`，包含 SQL 实算数字、活跃目标对照、
/// 非目标精力说明与来源覆盖说明，同步到副设备即可直接渲染并继续追问。
class PeriodReviewBubble extends ConsumerStatefulWidget {
  final Message message;

  const PeriodReviewBubble({super.key, required this.message});

  @override
  ConsumerState<PeriodReviewBubble> createState() => _PeriodReviewBubbleState();
}

class _PeriodReviewBubbleState extends ConsumerState<PeriodReviewBubble> {
  static const _prefix = 'period-review-v1\n';
  final Set<int> _addedTodoIndexes = {};
  bool _busyTodo = false;

  Map<String, dynamic>? _parsePayload() {
    final content = widget.message.content.trim();
    if (!content.startsWith(_prefix)) return null;
    try {
      final decoded = jsonDecode(content.substring(_prefix.length));
      return decoded is Map<String, dynamic> ? decoded : null;
    } catch (_) {
      return null;
    }
  }

  String _periodLabel(BuildContext context, String periodType) {
    return switch (periodType) {
      'day' => context.l10n.reviewCardDayBadge,
      'week' => context.l10n.reviewCardWeekBadge,
      'month' => context.l10n.reviewCardMonthBadge,
      _ => context.l10n.reviewCardDayBadge,
    };
  }

  (String, Color) _statusBadge(BuildContext context, String status) {
    return switch (status) {
      'on_track' => (context.l10n.reviewCardStatusOnTrack, AppTheme.success),
      'slow' => (context.l10n.reviewCardStatusSlow, AppTheme.warning),
      'off_track' => (context.l10n.reviewCardStatusOffTrack, AppTheme.error),
      'stalled' => (
        context.l10n.reviewCardStatusStalled,
        AppTheme.textSecondary,
      ),
      _ => (context.l10n.reviewCardStatusNoEvidence, AppTheme.textTertiary),
    };
  }

  Future<void> _addNextStepTodo(int idx, String step, String periodLabel) async {
    if (_busyTodo || step.trim().isEmpty) return;
    setState(() => _busyTodo = true);
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.createTodo(title: step.trim(), note: periodLabel);
      ref.invalidate(todosProvider);
      if (!mounted) return;
      setState(() => _addedTodoIndexes.add(idx));
      FeedbackToast.of(context).show(
        SnackBar(
          content: Text(context.l10n.reviewCardTodoAdded),
          behavior: SnackBarBehavior.floating,
        ),
      );
    } catch (e) {
      if (!mounted) return;
      FeedbackToast.of(context).show(
        SnackBar(
          content: AppErrorMessage(
            action: context.l10n.reviewCardAddTodo,
            error: e,
          ),
          behavior: SnackBarBehavior.floating,
        ),
      );
    } finally {
      if (mounted) setState(() => _busyTodo = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final data = _parsePayload();
    if (data == null) return const SizedBox.shrink();

    final scale = ref.watch(settingsProvider.select(chatTypeScaleOf));
    final bubbleStyle = ChatBubbleStyle.of(context);
    final periodType = (data['period_type'] as String?) ?? 'day';
    final periodLabel = _periodLabel(context, periodType);
    final startDate = (data['start_date'] as String?) ?? '';
    final endDate = (data['end_date'] as String?) ?? '';
    final dateRange = startDate == endDate || endDate.isEmpty
        ? startDate
        : '$startDate ~ $endDate';
    final eventCount = (data['event_count'] as num?)?.toInt() ?? 0;
    final todoDoneCount = (data['todo_done_count'] as num?)?.toInt() ?? 0;
    final headline = (data['headline'] as String?)?.trim() ?? '';
    final summary = (data['execution_summary'] as String?)?.trim() ?? '';
    final offGoalNote = (data['off_goal_note'] as String?)?.trim() ?? '';
    final provenance = (data['provenance'] as String?)?.trim() ?? '';
    final alignments = (data['goal_alignments'] as List? ?? const [])
        .whereType<Map>()
        .toList();

    return SelectionArea(
      child: Padding(
        padding: const EdgeInsets.only(bottom: AppTheme.space4),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Container(
              width: bubbleStyle.isLight ? 32 : 30,
              height: bubbleStyle.isLight ? 32 : 30,
              decoration: BoxDecoration(
                color: AppTheme.accentPrimary.withValues(alpha: 0.12),
                shape: BoxShape.circle,
                border: Border.all(
                  color: AppTheme.accentPrimary.withValues(alpha: 0.25),
                ),
              ),
              child: Icon(
                Icons.fact_check_outlined,
                size: DesignTokens.iconMicro,
                color: bubbleStyle.accentInk,
              ),
            ),
            const SizedBox(width: AppTheme.space3),
            Flexible(
              child: ConstrainedBox(
                constraints: BoxConstraints(
                  maxWidth: bubbleStyle.assistantMaxWidth,
                ),
                child: Material(
                  color: Colors.transparent,
                  child: Container(
                    padding: EdgeInsets.symmetric(
                      horizontal: bubbleStyle.isLight ? 16 : 14,
                      vertical: 12,
                    ),
                    decoration: bubbleStyle.assistantCard(
                      emphasized: true,
                      darkBorder: AppTheme.accentPrimary.withValues(
                        alpha: 0.32,
                      ),
                    ),
                    child: ContentFontScope(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Wrap(
                            spacing: AppTheme.space2,
                            runSpacing: AppTheme.space1,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: [
                              Container(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: AppTheme.space2,
                                  vertical: 2,
                                ),
                                decoration: BoxDecoration(
                                  color: AppTheme.accentPrimary.withValues(
                                    alpha: 0.12,
                                  ),
                                  borderRadius: BorderRadius.circular(
                                    AppTheme.radiusSmall,
                                  ),
                                ),
                                child: Text(
                                  periodLabel,
                                  style: TextStyle(
                                    fontSize: scale.meta,
                                    fontWeight: FontWeight.w600,
                                    color: bubbleStyle.accentInk,
                                  ),
                                ),
                              ),
                              if (dateRange.isNotEmpty)
                                Text(
                                  dateRange,
                                  style: TextStyle(
                                    fontSize: scale.meta,
                                    color: bubbleStyle.metadataColor,
                                    fontFeatures: const [
                                      FontFeature.tabularFigures(),
                                    ],
                                  ),
                                ),
                              Text(
                                context.l10n.reviewCardStatsSummary(
                                  eventCount,
                                  todoDoneCount,
                                ),
                                style: TextStyle(
                                  fontSize: scale.meta,
                                  color: bubbleStyle.metadataColor,
                                  fontFeatures: const [
                                    FontFeature.tabularFigures(),
                                  ],
                                ),
                              ),
                            ],
                          ),
                          if (headline.isNotEmpty) ...[
                            const SizedBox(height: AppTheme.space2),
                            Text(
                              headline,
                              style: TextStyle(
                                fontSize: scale.bubble,
                                fontWeight: FontWeight.w600,
                                color: AppTheme.textPrimary,
                                height: 1.45,
                              ),
                            ),
                          ],
                          if (summary.isNotEmpty) ...[
                            const SizedBox(height: AppTheme.space2),
                            Text(
                              summary,
                              style: TextStyle(
                                fontSize: scale.bubble,
                                color: AppTheme.textPrimary,
                                height: 1.55,
                              ),
                            ),
                          ],
                          const SizedBox(height: AppTheme.space3),
                          Text(
                            context.l10n.reviewCardGoalSection,
                            style: TextStyle(
                              fontSize: scale.meta,
                              fontWeight: FontWeight.w600,
                              color: AppTheme.textSecondary,
                            ),
                          ),
                          const SizedBox(height: AppTheme.space2),
                          if (alignments.isEmpty)
                            Text(
                              context.l10n.reviewCardNoActiveGoals,
                              style: TextStyle(
                                fontSize: scale.meta,
                                color: AppTheme.textTertiary,
                                height: 1.5,
                              ),
                            )
                          else
                            for (var i = 0; i < alignments.length; i++)
                              _buildAlignmentItem(
                                context,
                                i,
                                alignments[i],
                                periodLabel,
                                scale,
                                bubbleStyle,
                              ),
                          if (offGoalNote.isNotEmpty) ...[
                            const SizedBox(height: AppTheme.space2),
                            Container(
                              width: double.infinity,
                              padding: const EdgeInsets.all(AppTheme.space2),
                              decoration: BoxDecoration(
                                color: AppTheme.surface2.withValues(alpha: 0.45),
                                borderRadius: BorderRadius.circular(
                                  AppTheme.radiusSmall,
                                ),
                              ),
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Text(
                                    context.l10n.reviewCardOffGoalLabel,
                                    style: TextStyle(
                                      fontSize: scale.meta,
                                      fontWeight: FontWeight.w600,
                                      color: AppTheme.textSecondary,
                                    ),
                                  ),
                                  const SizedBox(height: 2),
                                  Text(
                                    offGoalNote,
                                    style: TextStyle(
                                      fontSize: scale.meta,
                                      color: AppTheme.textSecondary,
                                      height: 1.5,
                                    ),
                                  ),
                                ],
                              ),
                            ),
                          ],
                          if (provenance.isNotEmpty) ...[
                            const SizedBox(height: AppTheme.space2),
                            Text(
                              provenance,
                              style: TextStyle(
                                fontSize: scale.meta,
                                color: bubbleStyle.metadataColor,
                                height: 1.4,
                              ),
                            ),
                          ],
                          const SizedBox(height: AppTheme.space3),
                          OutlinedButton.icon(
                            onPressed: () {
                              ref
                                  .read(sidebarTabProvider.notifier)
                                  .set(SidebarTab.goal);
                            },
                            icon: Icon(
                              Icons.flag_outlined,
                              size: DesignTokens.iconMicro,
                            ),
                            style: OutlinedButton.styleFrom(
                              foregroundColor: AppTheme.textSecondary,
                              side: BorderSide(color: AppTheme.surface3),
                              visualDensity: VisualDensity.compact,
                            ),
                            label: Text(context.l10n.reviewCardOpenGoal),
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildAlignmentItem(
    BuildContext context,
    int index,
    Map item,
    String periodLabel,
    ChatTypeScale scale,
    ChatBubbleStyle bubbleStyle,
  ) {
    final goalId = (item['goal_id'] as String?) ?? '';
    final goalContent = (item['goal_content'] as String?) ?? '';
    final status = (item['status'] as String?) ?? 'no_direct_evidence';
    final assessment = (item['assessment'] as String?) ?? '';
    final nextStep = (item['next_step'] as String?)?.trim() ?? '';
    final (statusText, statusColor) = _statusBadge(context, status);
    final addedTodo = _addedTodoIndexes.contains(index);

    return Padding(
      padding: const EdgeInsets.only(bottom: AppTheme.space2),
      child: Material(
        color: AppTheme.surface1.withValues(alpha: 0.65),
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(AppTheme.radiusSmall),
          side: BorderSide(color: AppTheme.surface3),
        ),
        child: Padding(
          padding: const EdgeInsets.all(AppTheme.space2),
          child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: InkWell(
                  borderRadius: BorderRadius.circular(AppTheme.radiusSmall),
                  onTap: goalId.isEmpty
                      ? null
                      : () {
                          ref
                              .read(sidebarTabProvider.notifier)
                              .set(SidebarTab.goal);
                          ref
                              .read(selectedGoalIdProvider.notifier)
                              .set(goalId);
                        },
                  child: Text(
                    goalContent,
                    style: TextStyle(
                      fontSize: scale.meta,
                      fontWeight: FontWeight.w600,
                      color: AppTheme.textPrimary,
                    ),
                  ),
                ),
              ),
              const SizedBox(width: AppTheme.space2),
              Container(
                padding: const EdgeInsets.symmetric(
                  horizontal: AppTheme.space2,
                  vertical: 2,
                ),
                decoration: BoxDecoration(
                  color: statusColor.withValues(alpha: 0.12),
                  borderRadius: BorderRadius.circular(AppTheme.radiusSmall),
                ),
                child: Text(
                  statusText,
                  style: TextStyle(
                    fontSize: scale.meta,
                    fontWeight: FontWeight.w600,
                    color: statusColor,
                  ),
                ),
              ),
            ],
          ),
          if (assessment.isNotEmpty) ...[
            const SizedBox(height: AppTheme.space1),
            Text(
              assessment,
              style: TextStyle(
                fontSize: scale.meta,
                color: AppTheme.textSecondary,
                height: 1.5,
              ),
            ),
          ],
          if (nextStep.isNotEmpty) ...[
            const SizedBox(height: AppTheme.space1),
            Wrap(
              spacing: AppTheme.space2,
              runSpacing: AppTheme.space1,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                Text(
                  '${context.l10n.reviewCardNextStepLabel}$nextStep',
                  style: TextStyle(
                    fontSize: scale.meta,
                    color: AppTheme.textTertiary,
                    height: 1.4,
                  ),
                ),
                if (!addedTodo)
                  TextButton(
                    onPressed: _busyTodo
                        ? null
                        : () => _addNextStepTodo(index, nextStep, periodLabel),
                    style: TextButton.styleFrom(
                      foregroundColor: bubbleStyle.accentInk,
                      visualDensity: VisualDensity.compact,
                      padding: const EdgeInsets.symmetric(horizontal: 6),
                      minimumSize: Size.zero,
                      tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                    ),
                    child: Text(context.l10n.reviewCardAddTodo),
                  )
                else
                  Text(
                    context.l10n.reviewCardTodoAdded,
                    style: TextStyle(
                      fontSize: scale.meta,
                      color: AppTheme.success,
                    ),
                  ),
              ],
            ),
          ],
        ],
      ),
        ),
      ),
    );
  }
}
