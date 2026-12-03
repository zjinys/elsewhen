part of '../settings_screen.dart';

// ignore_for_file: invalid_use_of_protected_member — setState 从 State 子类方法平移至 extension，receiver 类型不变

//! 规则偏好、命中反馈与规则内容区。
extension _RulesPrefs on _SettingsScreenState {
  /// 提醒（事件旁可见）、其余进每日回顾聚合。review_only 全部聚合；off 彻底
  /// 关闭——预筛根本不跑。设计红线：分级防打扰，任何「默认全开」以失败论，
  /// 因此即时提醒只给高置信命中，且用户随时可整体关闭。
  Widget _buildRuleTriggerPrefs() {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          context.l10n.l6EventRemindersaa957,
          style: TextStyle(
            color: AppTheme.textSecondary,
            fontSize: TypographyTokens.secondary,
          ),
        ),
        const SizedBox(height: AppTheme.space2),
        SegmentedButton<String>(
          segments: [
            ButtonSegment(
              value: 'instant',
              label: Text(context.l10n.l6ImmediateAndInReviewsd066b),
            ),
            ButtonSegment(
              value: 'review_only',
              label: Text(context.l10n.l6ReviewsOnly71ead),
            ),
            ButtonSegment(value: 'off', label: Text(context.l10n.close)),
          ],
          selected: {_ruleTriggerMode},
          onSelectionChanged: (selection) async {
            final mode = selection.first;
            try {
              final repo =
                  ref.read(storageRepositoryProvider) as RustBridgeRepository;
              await repo.setRuleTriggerMode(mode);
              if (!mounted) return;
              setState(() => _ruleTriggerMode = mode);
            } catch (e) {
              if (!mounted) return;
              FeedbackToast.of(context).show(
                SnackBar(
                  content: AppErrorMessage(
                    action: context.l10n.load,
                    error: _settingsFailure(
                      context.l10n.l6SaveReminderPreferencese0188,
                      e,
                    ),
                  ),
                ),
              );
            }
          },
        ),
      ],
    );
  }

  /// 情感回访（D6）：低打扰回引「被记住的事」，只在打开应用时可能出现，
  /// 绝不做系统级推送。频率上限可配；关闭后检查路径零查询（零侵入）。
  Widget _buildCompanionRevisitPrefs() {
    return Row(
      children: [
        Text(
          context.l10n.l6EmotionalCheckIns74925,
          style: TextStyle(
            color: AppTheme.textSecondary,
            fontSize: TypographyTokens.secondary,
          ),
        ),
        const Spacer(),
        if (!_companionPrefsLoading)
          DropdownButton<int>(
            value: _companionIntervalDays,
            underline: const SizedBox.shrink(),
            style: TextStyle(color: AppTheme.textSecondary, fontSize: 12),
            items: [
              DropdownMenuItem(
                value: 3,
                child: Text(context.l10n.l63Daysb30a9),
              ),
              DropdownMenuItem(
                value: 7,
                child: Text(context.l10n.l67Daysecfe0),
              ),
              DropdownMenuItem(
                value: 14,
                child: Text(context.l10n.l614Days1e982),
              ),
              DropdownMenuItem(
                value: 30,
                child: Text(context.l10n.l630Daysff788),
              ),
            ],
            onChanged: (days) async {
              if (days == null) return;
              await _saveCompanionPrefs(_companionRevisitEnabled, days);
            },
          ),
        Switch(
          value: _companionRevisitEnabled,
          onChanged: _companionPrefsLoading
              ? null
              : (enabled) =>
                    _saveCompanionPrefs(enabled, _companionIntervalDays),
        ),
      ],
    );
  }

  Future<void> _saveCompanionPrefs(bool enabled, int intervalDays) async {
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.setCompanionPrefs(
        enabled: enabled,
        intervalDays: intervalDays,
      );
      if (!mounted) return;
      setState(() {
        _companionRevisitEnabled = enabled;
        _companionIntervalDays = intervalDays;
      });
    } catch (e) {
      if (!mounted) return;
      FeedbackToast.of(context).show(
        SnackBar(
          content: AppErrorMessage(
            action: context.l10n.load,
            error: _settingsFailure(
              context.l10n.l6SaveRevisitPreferences8123a,
              e,
            ),
          ),
        ),
      );
    }
  }

  Future<void> _setHitFeedback(RuleHit hit, String feedback) async {
    final next = hit.feedback == feedback ? null : feedback;
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.setRuleHitFeedback(hit.id, next);
      // 回读真实状态（不让乐观更新说谎）
      final hits = await repo.listRecentRuleHits(limit: 8);
      if (!mounted) return;
      setState(() => _recentRuleHits = hits);
    } catch (e) {
      if (!mounted) return;
      FeedbackToast.of(context).show(
        SnackBar(
          content: AppErrorMessage(
            action: context.l10n.load,
            error: _settingsFailure(
              context.l10n.l6RecordReminderFeedbackcfbf1,
              e,
            ),
          ),
        ),
      );
    }
  }

  /// 最近提醒（D6）：每条可标「有用 / 不相关」，再点一次即清除。
  /// 反馈只记录在本地命中行上，没有任何自动行为消费它。
  /// 对话影子校验审查面（迁移 54）：展示聊天里预筛命中的规则与后台判定
  /// 状态。只读展示——影子校验绝不改写对话，这里也不提供会反向影响对话
  /// 的操作；excluded（判定不适用）默认收起不打扰。
  Widget _buildChatRuleHits() {
    final dark = Theme.of(context).brightness == Brightness.dark;
    String label(String status) => switch (status) {
      'pending' => context.l10n.l6Assessingd7b92,
      'stale' => context.l10n.ruleEvidenceStale,
      'gap' => context.l10n.ruleEvidenceGap,
      'applicable' => context.l10n.l6FollowedInConversationa3d02,
      _ => context.l10n.l6NotApplicableeec46,
    };
    IconData icon(String status) => status == 'applicable'
        ? Icons.verified_outlined
        : Icons.hourglass_top_outlined;
    final visible = _recentChatRuleHits
        .where((h) => h.status != 'excluded')
        .toList();
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: AppTheme.surface2.withValues(alpha: dark ? 0.78 : 0.95),
        borderRadius: BorderRadius.circular(12),
        border: DesignTokens.hairlineBorder(dark),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            context.l10n.l6RuleContextsInConversationsEvaluatedSilently95c0c,
            style: TextStyle(
              color: AppTheme.textSecondary,
              fontSize: TypographyTokens.secondary,
              fontWeight: FontWeight.w600,
            ),
          ),
          const SizedBox(height: AppTheme.space2),
          for (final (i, hit) in visible.indexed) ...[
            if (i > 0) const SizedBox(height: 6),
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Padding(
                  padding: const EdgeInsets.only(top: 2),
                  child: Icon(
                    icon(hit.status),
                    size: DesignTokens.iconMicro,
                    color: hit.status == 'applicable'
                        ? AppTheme.accentPrimary
                        : AppTheme.textTertiary,
                  ),
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    '[${label(hit.status)}] ${hit.ruleContent}',
                    style: TextStyle(
                      color: AppTheme.textSecondary,
                      fontSize: TypographyTokens.secondary,
                      height: 1.45,
                    ),
                  ),
                ),
              ],
            ),
          ],
        ],
      ),
    );
  }

  Widget _buildRecentRuleHits() {
    final dark = Theme.of(context).brightness == Brightness.dark;
    final helpfulCount = _recentRuleHits
        .where((h) => h.feedback == 'helpful')
        .length;
    final notRelevantCount = _recentRuleHits
        .where((h) => h.feedback == 'not_relevant')
        .length;
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: AppTheme.surface2.withValues(alpha: dark ? 0.78 : 0.95),
        borderRadius: BorderRadius.circular(12),
        border: DesignTokens.hairlineBorder(dark),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Text(
                context.l10n.l6RecentReminderse3fba,
                style: TextStyle(
                  color: AppTheme.textSecondary,
                  fontSize: TypographyTokens.secondary,
                  fontWeight: FontWeight.w600,
                ),
              ),
              const Spacer(),
              if (helpfulCount > 0 || notRelevantCount > 0)
                Text(
                  context.l10n.l6HelpfulArg0NotRelevantArg18e65c(
                    (helpfulCount).toString(),
                    (notRelevantCount).toString(),
                  ),
                  style: TextStyle(
                    color: AppTheme.textTertiary,
                    fontSize: TypographyTokens.micro,
                  ),
                ),
            ],
          ),
          const SizedBox(height: AppTheme.space2),
          for (final (i, hit) in _recentRuleHits.indexed) ...[
            if (i > 0) const SizedBox(height: 6),
            Row(
              crossAxisAlignment: CrossAxisAlignment.center,
              children: [
                Icon(
                  hit.isNotified
                      ? Icons.notifications_active_outlined
                      : Icons.inbox_outlined,
                  size: DesignTokens.iconMicro,
                  color: hit.isNotified
                      ? AppTheme.accentPrimary
                      : AppTheme.textTertiary,
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    '${hit.ruleContent} · ${DateFormat('MM-dd HH:mm').format(hit.createdAt.toLocal())}',
                    style: TextStyle(
                      color: AppTheme.textSecondary,
                      fontSize: TypographyTokens.secondary,
                      height: 1.45,
                    ),
                  ),
                ),
                SizedBox(
                  width: 30,
                  height: 26,
                  child: IconButton(
                    padding: EdgeInsets.zero,
                    iconSize: DesignTokens.icon,
                    tooltip: context.l10n.entityGuidanceHelpful,
                    icon: Icon(
                      hit.feedback == 'helpful'
                          ? Icons.thumb_up
                          : Icons.thumb_up_outlined,
                    ),
                    color: hit.feedback == 'helpful'
                        ? AppTheme.accentPrimary
                        : AppTheme.textTertiary,
                    onPressed: () => _setHitFeedback(hit, 'helpful'),
                  ),
                ),
                const SizedBox(width: 2),
                SizedBox(
                  width: 30,
                  height: 26,
                  child: IconButton(
                    padding: EdgeInsets.zero,
                    iconSize: DesignTokens.icon,
                    tooltip: context.l10n.entityGuidanceNotRelevant,
                    icon: Icon(
                      hit.feedback == 'not_relevant'
                          ? Icons.thumb_down
                          : Icons.thumb_down_outlined,
                    ),
                    color: hit.feedback == 'not_relevant'
                        ? AppTheme.accentPrimary
                        : AppTheme.textTertiary,
                    onPressed: () => _setHitFeedback(hit, 'not_relevant'),
                  ),
                ),
              ],
            ),
          ],
        ],
      ),
    );
  }

  Future<void> _editRuleTrigger(Rule rule) async {
    final keywordsController = TextEditingController(
      text: rule.triggerKeywords.join(', '),
    );
    var scene = rule.triggerScene;
    var alwaysCheck = rule.alwaysCheck;
    final saved = await showDialog<bool>(
      context: context,
      builder: (dialogContext) => StatefulBuilder(
        builder: (dialogContext, setDialogState) => AlertDialog(
          scrollable: true,
          title: Text(context.l10n.l6TriggerConditionsf5c95),
          content: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                rule.content,
                style: TextStyle(
                  color: AppTheme.textSecondary,
                  fontSize: 12,
                  height: 1.4,
                ),
              ),
              const SizedBox(height: AppTheme.space4),
              TextField(
                controller: keywordsController,
                decoration: InputDecoration(
                  labelText: context
                      .l10n
                      .l6TriggerKeywordsCommaSeparatedBlankDisablesdae9a,
                  hintText: context.l10n.l6ForExampleProjectXDeadlinef216a,
                ),
              ),
              const SizedBox(height: AppTheme.space4),
              SwitchListTile(
                contentPadding: EdgeInsets.zero,
                title: Text(context.l10n.ruleAlwaysCheck),
                value: alwaysCheck,
                onChanged: (value) => setDialogState(() => alwaysCheck = value),
              ),
              DropdownButtonFormField<String>(
                initialValue: scene.isEmpty ? '' : scene,
                decoration: InputDecoration(
                  labelText: context.l10n.l6TriggerContext02570,
                ),
                items: [
                  DropdownMenuItem(
                    value: '',
                    child: Text(context.l10n.l6AllContexts39fdd),
                  ),
                  DropdownMenuItem(
                    value: 'capture',
                    child: Text(context.l10n.l6QuickCapturecfe6c),
                  ),
                  DropdownMenuItem(
                    value: 'conversation',
                    child: Text(context.l10n.conversation),
                  ),
                  DropdownMenuItem(
                    value: 'daily_review',
                    child: Text(context.l10n.l6DailyReview6bea3),
                  ),
                ],
                onChanged: (value) => setDialogState(() => scene = value ?? ''),
              ),
            ],
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.of(dialogContext).pop(false),
              child: Text(context.l10n.cancel),
            ),
            FilledButton(
              onPressed: () => Navigator.of(dialogContext).pop(true),
              child: Text(context.l10n.save),
            ),
          ],
        ),
      ),
    );
    if (saved != true) return;
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final keywords = keywordsController.text
          .split(RegExp(r'[,，\n]'))
          .map((kw) => kw.trim())
          .where((kw) => kw.isNotEmpty)
          .toList();
      await repo.setRuleTrigger(
        rule.id,
        triggerScene: scene,
        alwaysCheck: alwaysCheck,
        triggerKeywords: keywords,
      );
      if (!mounted) return;
      await _loadRules();
    } catch (e) {
      if (!mounted) return;
      FeedbackToast.of(context).show(
        SnackBar(
          content: AppErrorMessage(
            action: context.l10n.load,
            error: _settingsFailure(
              context.l10n.l6SaveTriggerConditions8e04c,
              e,
            ),
          ),
        ),
      );
    }
  }

  Future<void> _deleteRule(Rule rule) async {
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.deleteRule(rule.id);
      if (!mounted) return;
      setState(() => _rules.removeWhere((r) => r.id == rule.id));
    } catch (e) {
      if (!mounted) return;
      FeedbackToast.of(context).show(
        SnackBar(
          content: AppErrorMessage(
            action: context.l10n.load,
            error: _settingsFailure(context.l10n.l6DeleteRulef9ad3, e),
          ),
        ),
      );
    }
  }

  Widget _buildRulesTab() {
    final dark = Theme.of(context).brightness == Brightness.dark;
    return SingleChildScrollView(
      padding: const EdgeInsets.all(AppTheme.space6),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          _buildSection(
            title: context.l10n.l6PersonalRules03b44,
            icon: Icons.rule_outlined,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Container(
                  width: double.infinity,
                  padding: const EdgeInsets.all(14),
                  decoration: BoxDecoration(
                    color: AppTheme.surface2.withValues(
                      alpha: dark ? 0.85 : 1.0,
                    ),
                    borderRadius: BorderRadius.circular(12),
                    border: DesignTokens.hairlineBorder(dark),
                  ),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      _buildRuleTriggerPrefs(),
                      Padding(
                        padding: const EdgeInsets.symmetric(vertical: 12),
                        child: Divider(
                          height: 1,
                          thickness: 0.5,
                          color: dark
                              ? Colors.white.withValues(alpha: 0.08)
                              : const Color(0xFF1E2638).withValues(alpha: 0.08),
                        ),
                      ),
                      _buildCompanionRevisitPrefs(),
                    ],
                  ),
                ),
                const SizedBox(height: AppTheme.space4),
                _buildRulesContent(),
                if (_recentRuleHits.isNotEmpty) ...[
                  const SizedBox(height: AppTheme.space4),
                  _buildRecentRuleHits(),
                ],
                if (_recentChatRuleHits.any((h) => h.status != 'excluded')) ...[
                  const SizedBox(height: AppTheme.space4),
                  _buildChatRuleHits(),
                ],
                Padding(
                  padding: const EdgeInsets.only(top: 12),
                  child: ChatProposalReviewButton(
                    conversationId: null,
                    label: context.l10n.l6ReviewHistoryIsNotAPersonaldee4d,
                    onChanged: _loadRules,
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: AppTheme.space6),
          _buildSection(
            title: context.l10n.l6UserModel88c56,
            icon: Icons.account_tree_outlined,
            child: _buildUserModelContent(),
          ),
        ],
      ),
    );
  }

  Widget _buildRulesContent() {
    final dark = Theme.of(context).brightness == Brightness.dark;
    if (_rulesLoading) {
      return const Padding(
        padding: EdgeInsets.symmetric(vertical: 16),
        child: Center(
          child: SizedBox(
            width: 22,
            height: 22,
            child: CircularProgressIndicator(strokeWidth: 2),
          ),
        ),
      );
    }
    // 读取失败时不能落进下面的「还没有规则」引导——那会把故障说成用户没沉淀过经验。
    final rulesError = _buildLoadErrorHint(_secRules);
    if (rulesError != null) return rulesError;
    if (_rules.isEmpty) {
      return Text(
        context.l10n.l6NoRulesYetWhenYouDiscuss96049,
        style: TextStyle(
          color: AppTheme.textSecondary,
          fontSize: 14,
          height: 1.6,
        ),
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        for (var i = 0; i < _rules.length; i++) ...[
          if (i > 0) const SizedBox(height: 8),
          _buildRuleCard(_rules[i], dark),
        ],
      ],
    );
  }

  Widget _buildRuleCard(Rule rule, bool dark) {
    final sceneLabel = switch (rule.triggerScene) {
      'capture' => context.l10n.l6QuickCapturecfe6c,
      'conversation' => context.l10n.conversation,
      'daily_review' => context.l10n.l6DailyReview6bea3,
      _ => '',
    };
    return Container(
      padding: const EdgeInsets.fromLTRB(14, 12, 8, 12),
      decoration: BoxDecoration(
        color: AppTheme.surface2.withValues(alpha: dark ? 0.85 : 1.0),
        borderRadius: BorderRadius.circular(12),
        border: DesignTokens.hairlineBorder(dark),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Container(
            width: 28,
            height: 28,
            margin: const EdgeInsets.only(top: 1),
            decoration: BoxDecoration(
              color: AppTheme.success.withValues(alpha: 0.12),
              borderRadius: BorderRadius.circular(8),
            ),
            child: Icon(
              Icons.check_circle_outline,
              size: 15,
              color: AppTheme.success,
            ),
          ),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  rule.content,
                  style: TextStyle(
                    color: AppTheme.textPrimary,
                    fontSize: TypographyTokens.body,
                    height: 1.55,
                  ),
                ),
                if (rule.hasTrigger) ...[
                  const SizedBox(height: 8),
                  Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 8,
                      vertical: 3,
                    ),
                    decoration: BoxDecoration(
                      color: AppTheme.accentPrimary.withValues(
                        alpha: dark ? 0.12 : 0.08,
                      ),
                      borderRadius: BorderRadius.circular(6),
                      border: Border.all(
                        color: AppTheme.accentPrimary.withValues(
                          alpha: dark ? 0.25 : 0.18,
                        ),
                        width: 0.5,
                      ),
                    ),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Icon(
                          Icons.notifications_active_outlined,
                          size: 11,
                          color: AppTheme.accentPrimary,
                        ),
                        const SizedBox(width: 5),
                        Flexible(
                          child: Text(
                            [
                              if (sceneLabel.isNotEmpty) sceneLabel,
                              rule.triggerKeywords.join(', '),
                            ].join(' · '),
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(
                              fontSize: TypographyTokens.micro,
                              color: AppTheme.textSecondary,
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ],
              ],
            ),
          ),
          const SizedBox(width: 4),
          IconButton(
            icon: Icon(
              rule.hasTrigger
                  ? Icons.notifications_active_outlined
                  : Icons.notifications_none,
              size: DesignTokens.icon,
            ),
            color: rule.hasTrigger
                ? AppTheme.accentPrimary
                : AppTheme.textTertiary,
            tooltip: rule.hasTrigger
                ? context.l10n.l6TriggerConditionsConfigureda3704
                : context.l10n.l6ConfigureTriggerConditions168ff,
            onPressed: () => _editRuleTrigger(rule),
          ),
          IconButton(
            icon: const Icon(Icons.delete_outline, size: 18),
            color: AppTheme.textTertiary,
            tooltip: context.l10n.l6DeleteRulef9ad3,
            onPressed: () => _deleteRule(rule),
          ),
        ],
      ),
    );
  }

  Widget _buildSection({
    required String title,
    required IconData icon,
    required Widget child,
    Widget? trailing,
    VoidCallback? onTitleTap,
  }) {
    return Container(
      padding: const EdgeInsets.all(22),
      decoration: BoxDecoration(
        color: AppTheme.surface1.withValues(alpha: 0.75),
        borderRadius: BorderRadius.circular(16),
        border: Border.all(color: AppTheme.surface3.withValues(alpha: 0.6)),
        boxShadow: [
          BoxShadow(
            color: Colors.black.withValues(alpha: 0.12),
            blurRadius: 10,
            offset: const Offset(0, 3),
          ),
        ],
      ),
      // 透明 Material 垫底：带背景色的 DecoratedBox 不能挡在 ListTile 与其
      // Material 祖先之间，否则 CheckboxListTile（如主人端配对同意勾选）的
      // 背景/水波纹不可见，debug 模式直接断言崩。
      child: Material(
        type: MaterialType.transparency,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Container(
                  padding: const EdgeInsets.all(8),
                  decoration: BoxDecoration(
                    color: AppTheme.accentPrimary.withValues(alpha: 0.12),
                    borderRadius: BorderRadius.circular(8),
                  ),
                  child: Icon(icon, color: AppTheme.accentPrimary, size: 20),
                ),
                const SizedBox(width: 12),
                GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  onTap: onTitleTap,
                  child: Text(
                    title,
                    style: TextStyle(
                      fontSize: 16,
                      fontWeight: FontWeight.w600,
                      color: AppTheme.textPrimary,
                      letterSpacing: -0.2,
                    ),
                  ),
                ),
                if (trailing != null) ...[const Spacer(), trailing],
              ],
            ),
            const SizedBox(height: 18),
            child,
          ],
        ),
      ),
    );
  }
}
