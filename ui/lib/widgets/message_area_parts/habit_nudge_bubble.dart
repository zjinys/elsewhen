part of '../message_area.dart';

/// 主对话里的习惯问候卡：问题 + 按习惯定制的完成/未完成按钮。
///
/// 数据三条线：
/// - 消息本身带 `kind='habit_nudge'` 与 `ref='<nudge_id>:<date>'`；
/// - 计划来自 `habitNudgePlanProvider`（按钮文案/记录句）；
/// - 本机状态来自 `habitNudgeStatesProvider`（已回答/已推迟/已补问）；
/// - 已同步的回答来自同一 ref 的 `habit_checkin` 消息（主设备回答后，
///   其他设备本地没有 fire 行，只能靠这条消息判断已回答）。
class HabitNudgeBubble extends ConsumerStatefulWidget {
  final Message message;
  final Message? checkin;
  final bool supersededByNewer;

  const HabitNudgeBubble({
    super.key,
    required this.message,
    this.checkin,
    this.supersededByNewer = false,
  });

  @override
  ConsumerState<HabitNudgeBubble> createState() => _HabitNudgeBubbleState();
}

class _HabitNudgeBubbleState extends ConsumerState<HabitNudgeBubble> {
  bool _busy = false;

  /// 建议卡被处理后的提示（「改时间」已保存 / 「暂停问候」已落库）。
  /// 本地状态即可：建议卡每天只出一张，处理后当天不会再触发。
  bool? _acted;

  @override
  Widget build(BuildContext context) {
    // 问候卡与对话气泡同基准推算字号（原 15.5/11/12）。
    final scale = ref.watch(settingsProvider.select(chatTypeScaleOf));
    final bubbleStyle = ChatBubbleStyle.of(context);
    final message = widget.message;
    final referenceParts = message.messageRef?.split(':') ?? const [];
    final nudgeId = referenceParts.isEmpty ? '' : referenceParts.first;
    final referenceDate = referenceParts.length > 1 ? referenceParts[1] : null;
    final planAsync = nudgeId.isEmpty
        ? null
        : ref.watch(habitNudgePlanProvider(nudgeId));
    final plan = planAsync?.value;
    // 计划已经关闭（不是「还在加载」）时，历史卡片不再提供回答入口。
    final planMissing =
        planAsync != null &&
        !planAsync.isLoading &&
        planAsync.hasValue &&
        plan == null;
    final states = ref.watch(habitNudgeStatesProvider).value ?? const [];
    HabitNudgeStateDto? state;
    for (final candidate in states) {
      if (candidate.nudgeId == nudgeId &&
          (referenceDate == null || candidate.localDate == referenceDate)) {
        state = candidate;
        break;
      }
    }
    final response = state?.response;
    // 主设备回答后，回答消息会同步到其他设备；那些设备没有本机 fire 行，
    // 因此 checkin 消息是跨设备判断「已回答」的权威来源。
    final checkinText = widget.checkin?.content;
    final answered =
        checkinText != null || response == 'done' || response == 'missed';
    final dismissed = checkinText == null && response == 'dismissed';
    final snoozed =
        checkinText == null &&
        !answered &&
        !dismissed &&
        state?.snoozeUntil != null;
    final superseded =
        checkinText == null &&
        !answered &&
        !dismissed &&
        !snoozed &&
        (widget.supersededByNewer ||
            (state?.messageId != null && state!.messageId != message.id));
    // 昨天的问候只作为历史记录，不能今天补点（补点会写错日期的事件）。
    final today = DateFormat('yyyy-MM-dd').format(DateTime.now());
    final stale = referenceDate != null && referenceDate != today;
    final active =
        !stale &&
        !planMissing &&
        !answered &&
        !dismissed &&
        !snoozed &&
        !superseded;

    final doneLabel = plan?.doneLabel ?? context.l10n.habitDoneFallback;
    final missedLabel = plan?.missedLabel ?? context.l10n.habitMissedFallback;
    final doneText = plan?.doneText ?? context.l10n.habitDoneTextFallback;
    final missedText = plan?.missedText ?? context.l10n.habitMissedTextFallback;
    // 连续忽略后的确定性建议卡（kind 由后端写入，文案不含回答按钮）。
    final isSuggestion = message.kind == 'habit_nudge_suggest';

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
                Icons.notifications_active_outlined,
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
                child: Container(
                  padding: EdgeInsets.symmetric(
                    horizontal: bubbleStyle.isLight ? 16 : 14,
                    vertical: 12,
                  ),
                  decoration: bubbleStyle.assistantCard(
                    emphasized: active,
                    darkBorder: active
                        ? AppTheme.accentPrimary.withValues(alpha: 0.32)
                        : AppTheme.surface3.withValues(alpha: 0.7),
                  ),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Text(
                            context.l10n.habitCheckin,
                            style: TextStyle(
                              fontSize: scale.meta,
                              fontWeight: FontWeight.w600,
                              color: bubbleStyle.accentInk,
                            ),
                          ),
                          Text(
                            ' • ${DateFormat.Hm(context.l10n.localeName).format(message.createdAt)}',
                            style: TextStyle(
                              fontSize: scale.meta,
                              color: bubbleStyle.metadataColor,
                            ),
                          ),
                        ],
                      ),
                      const SizedBox(height: 6),
                      Text(
                        message.content,
                        style: TextStyle(
                          fontSize: scale.bubble,
                          height: 1.55,
                          color: AppTheme.textPrimary,
                        ),
                      ),
                      const SizedBox(height: 12),
                      if (isSuggestion) ...[
                        // 建议卡：用户确认才落库，不自动改计划。暂停后 plan.enabled
                        // 变 false（revision 触发重读），卡片直接展示已暂停。
                        if (_acted == null &&
                            !stale &&
                            (plan == null || plan.enabled))
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: [
                              FilledButton(
                                onPressed: _busy ? null : _editTime,
                                style: FilledButton.styleFrom(
                                  backgroundColor: AppTheme.accentPrimary,
                                  foregroundColor: AppTheme.surface0,
                                  visualDensity: VisualDensity.compact,
                                ),
                                child: Text(context.l10n.changeTime),
                              ),
                              OutlinedButton(
                                onPressed: _busy ? null : _pause,
                                style: OutlinedButton.styleFrom(
                                  foregroundColor: AppTheme.textSecondary,
                                  side: BorderSide(color: AppTheme.surface3),
                                  visualDensity: VisualDensity.compact,
                                ),
                                child: Text(context.l10n.pauseCheckins),
                              ),
                            ],
                          )
                        else
                          Text(
                            _acted == true
                                ? context.l10n.checkinTimeUpdated
                                : context.l10n.checkinsPaused,
                            style: TextStyle(
                              fontSize: scale.button,
                              color: AppTheme.textTertiary,
                            ),
                          ),
                      ] else if (active) ...[
                        Wrap(
                          spacing: 8,
                          runSpacing: 8,
                          crossAxisAlignment: WrapCrossAlignment.center,
                          children: [
                            FilledButton(
                              onPressed: _busy
                                  ? null
                                  : () => _answer(done: true, text: doneText),
                              style: FilledButton.styleFrom(
                                backgroundColor: AppTheme.accentPrimary,
                                foregroundColor: AppTheme.surface0,
                                visualDensity: VisualDensity.compact,
                              ),
                              child: Text(doneLabel),
                            ),
                            OutlinedButton(
                              onPressed: _busy
                                  ? null
                                  : () =>
                                        _answer(done: false, text: missedText),
                              style: OutlinedButton.styleFrom(
                                foregroundColor: AppTheme.textSecondary,
                                side: BorderSide(color: AppTheme.surface3),
                                visualDensity: VisualDensity.compact,
                              ),
                              child: Text(missedLabel),
                            ),
                            // 只有写过本机 fire 行（主设备）才能推迟；加入设备
                            // 只同步到问候消息，没有本机 fire，点击会失败。
                            if (state != null)
                              TextButton(
                                onPressed: _busy ? null : _snooze,
                                style: TextButton.styleFrom(
                                  foregroundColor: AppTheme.textTertiary,
                                  visualDensity: VisualDensity.compact,
                                ),
                                child: Text(context.l10n.askLater),
                              ),
                            // 聊聊：预填主对话输入框，不自动发送。
                            TextButton(
                              onPressed: _busy
                                  ? null
                                  : () => _chatAbout(
                                      context.l10n.checkinDiscussSeed(
                                        missedText,
                                      ),
                                    ),
                              style: TextButton.styleFrom(
                                foregroundColor: AppTheme.textTertiary,
                                visualDensity: VisualDensity.compact,
                              ),
                              child: Text(context.l10n.discuss),
                            ),
                            TextButton(
                              onPressed: _busy ? null : _dismiss,
                              style: TextButton.styleFrom(
                                foregroundColor: AppTheme.textTertiary,
                                visualDensity: VisualDensity.compact,
                              ),
                              child: Text(context.l10n.skipToday),
                            ),
                          ],
                        ),
                        if (_busy) ...[
                          const SizedBox(height: 8),
                          LinearProgressIndicator(
                            minHeight: 2,
                            color: AppTheme.accentPrimary,
                            backgroundColor: AppTheme.surface3,
                          ),
                        ],
                      ] else
                      // 记了「没做」之后，提供「聊聊原因」入口（同样是预填不发送）。
                      if (response == 'missed' && !stale)
                        Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              context.l10n.recordedText(
                                checkinText ?? missedText,
                              ),
                              style: TextStyle(
                                fontSize: scale.button,
                                color: bubbleStyle.metadataColor,
                              ),
                            ),
                            TextButton(
                              onPressed: () => _chatAbout(
                                context.l10n.checkinDiscussSeed(missedText),
                              ),
                              style: TextButton.styleFrom(
                                foregroundColor: AppTheme.accentPrimary,
                                visualDensity: VisualDensity.compact,
                                padding: EdgeInsets.zero,
                              ),
                              child: Text(context.l10n.discussReason),
                            ),
                          ],
                        )
                      else if (answered)
                        Container(
                          margin: const EdgeInsets.only(top: 4),
                          padding: const EdgeInsets.symmetric(
                            horizontal: 10,
                            vertical: 5,
                          ),
                          decoration: BoxDecoration(
                            color: bubbleStyle.isLight
                                ? AppTheme.success.withValues(alpha: 0.10)
                                : AppTheme.success.withValues(alpha: 0.14),
                            borderRadius: BorderRadius.circular(8),
                            border: Border.all(
                              color: AppTheme.success.withValues(alpha: 0.28),
                              width: 0.5,
                            ),
                          ),
                          child: Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              Icon(
                                Icons.check_circle_outline,
                                size: 14,
                                color: AppTheme.success,
                              ),
                              const SizedBox(width: 6),
                              Text(
                                context.l10n.recordedText(
                                  checkinText ??
                                      (response == 'missed'
                                          ? missedText
                                          : doneText),
                                ),
                                style: TextStyle(
                                  fontSize: scale.button,
                                  fontWeight: FontWeight.w500,
                                  color: AppTheme.success,
                                ),
                              ),
                            ],
                          ),
                        )
                      else
                        Text(
                          _statusText(
                            response: response,
                            snoozed: snoozed,
                            superseded: superseded,
                            stale: stale,
                            planMissing: planMissing,
                            doneText: doneText,
                            missedText: missedText,
                          ),
                          style: TextStyle(
                            fontSize: scale.button,
                            color: bubbleStyle.metadataColor,
                          ),
                        ),
                    ],
                  ),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }

  /// 「聊聊」：把记录句预填进主对话输入框（追加「，因为」留待用户补全），
  /// 由 _MessageInput 监听填入，不自动发送。
  void _chatAbout(String seed) {
    ref
        .read(habitChatDraftProvider(widget.message.conversationId).notifier)
        .set(seed);
  }

  /// 建议卡「改时间」：按 slug 找到习惯页，复用「定期问我」设置对话框；
  /// 用户在对话框里确认保存后才落库（对话框自身负责写库与广播）。
  Future<void> _editTime() async {
    if (_busy) return;
    final nudgeId = widget.message.messageRef?.split(':').first ?? '';
    if (nudgeId.isEmpty) return;
    setState(() => _busy = true);
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final plan = await repo.getHabitNudge(nudgeId);
      if (!mounted || plan == null) return;
      final page = await ref.read(wikiPageProvider(plan.pageSlug).future);
      if (!mounted || page == null) return;
      final changed = await showHabitNudgeDialog(context, page: page);
      if (!mounted) return;
      if (changed == true) {
        setState(() => _acted = true);
        FeedbackToast.of(context).show(
          SnackBar(
            content: Text(context.l10n.checkinsUpdated),
            behavior: SnackBarBehavior.floating,
          ),
        );
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  /// 建议卡「暂停问候」：保留全部配置只把 enabled 置 false，用户可随时
  /// 在设置页恢复；这是确定性操作，不经 AI。
  Future<void> _pause() async {
    if (_busy) return;
    final nudgeId = widget.message.messageRef?.split(':').first ?? '';
    if (nudgeId.isEmpty) return;
    setState(() => _busy = true);
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final plan = await repo.getHabitNudge(nudgeId);
      if (!mounted || plan == null) return;
      await repo.saveHabitNudge(
        HabitNudgeInputDto(
          pageSlug: plan.pageSlug,
          question: plan.question,
          doneLabel: plan.doneLabel,
          doneText: plan.doneText,
          missedLabel: plan.missedLabel,
          missedText: plan.missedText,
          weekdays: plan.weekdays,
          localTime: plan.localTime,
          enabled: false,
        ),
      );
      if (!mounted) return;
      setState(() => _acted = false);
    } catch (e) {
      if (!mounted) return;
      FeedbackToast.of(context).show(
        SnackBar(
          content: Text(context.errorMessage(context.l10n.edit, e)),
          behavior: SnackBarBehavior.floating,
        ),
      );
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  String _statusText({
    required String? response,
    required bool snoozed,
    required bool superseded,
    required bool stale,
    required bool planMissing,
    required String doneText,
    required String missedText,
  }) {
    if (response == 'done') return context.l10n.recordedText(doneText);
    if (response == 'missed') return context.l10n.recordedText(missedText);
    if (response == 'dismissed') return context.l10n.checkinDismissed;
    if (snoozed) return context.l10n.checkinSnoozed;
    if (superseded) return context.l10n.checkinSuperseded;
    if (stale) return context.l10n.checkinExpired;
    if (planMissing) return context.l10n.checkinPlanClosed;
    return '';
  }

  Future<void> _answer({required bool done, required String text}) async {
    if (_busy) return;
    setState(() => _busy = true);
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final result = await repo.answerHabitNudge(widget.message.id, done);
      if (!mounted) return;
      showFeedbackToast(
        context,
        message: done && result.eventCreated
            ? context.l10n.checkinRecordedEvent
            : context.l10n.recordedText(text),
        kind: FeedbackKind.success,
      );
    } catch (e) {
      if (!mounted) return;
      FeedbackToast.of(context).show(
        SnackBar(
          content: Text(context.errorMessage(context.l10n.record, e)),
          behavior: SnackBarBehavior.floating,
        ),
      );
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _snooze() async {
    if (_busy) return;
    setState(() => _busy = true);
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.snoozeHabitNudge(widget.message.id);
      if (!mounted) return;
      FeedbackToast.of(context).show(
        SnackBar(
          content: Text(context.l10n.askAfterHour),
          behavior: SnackBarBehavior.floating,
        ),
      );
    } catch (e) {
      if (!mounted) return;
      FeedbackToast.of(context).show(
        SnackBar(
          content: Text(context.errorMessage(context.l10n.askLater, e)),
          behavior: SnackBarBehavior.floating,
        ),
      );
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _dismiss() async {
    if (_busy) return;
    setState(() => _busy = true);
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.dismissHabitNudge(widget.message.id);
    } catch (e) {
      if (!mounted) return;
      FeedbackToast.of(context).show(
        SnackBar(
          content: Text(context.errorMessage(context.l10n.edit, e)),
          behavior: SnackBarBehavior.floating,
        ),
      );
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }
}
