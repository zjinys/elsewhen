part of '../settings_screen.dart';

// ignore_for_file: invalid_use_of_protected_member — setState 从 State 子类方法平移至 extension，receiver 类型不变

//! 加载器与用户模型/规则情绪区（extension 平移，行为零变化）。
extension _DataRulesLoads on _SettingsScreenState {
  Future<void> _loadProviders() async {
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final list = await repo.listAiProviderConfigs();
      if (!mounted) return;
      setState(() {
        _providers = list;
        _providersLoading = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _providersLoading = false;
        _loadErrors[_secProviders] = '$e';
      });
      debugPrint('listAiProviderConfigs failed: $e');
    }
  }

  Future<void> _loadTokenUsage() async {
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final daily = await repo.getDailyTokenUsage(30);
      if (!mounted) return;
      setState(() {
        _dailyUsage = daily;
        _usageLoading = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _usageLoading = false;
        _loadErrors[_secTokenUsage] = '$e';
      });
      debugPrint('loadTokenUsage failed: $e');
    }
  }

  Future<void> _loadAnalysisJobStats() async {
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final stats = await repo.getAnalysisJobStats();
      if (!mounted) return;
      setState(() {
        _analysisJobStats = stats;
        _analysisJobStatsLoading = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _analysisJobStatsLoading = false;
        _loadErrors[_secAnalysisJobs] = '$e';
      });
      debugPrint('loadAnalysisJobStats failed: $e');
    }
  }

  Future<void> _loadDigestStats() async {
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final stats = await repo.getKnowledgeDigestStats();
      if (!mounted) return;
      setState(() {
        _digestStats = stats;
        _digestStatsLoading = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _digestStatsLoading = false;
        _loadErrors[_secDigest] = '$e';
      });
      debugPrint('loadDigestStats failed: $e');
    }
  }

  Future<void> _loadTweetService() async {
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final svc = await repo.getTweetFetchService();
      if (!mounted) return;
      setState(() => _tweetService = svc);
    } catch (e) {
      if (!mounted) return;
      setState(() => _loadErrors[_secTweetService] = '$e');
      debugPrint('loadTweetService failed: $e');
    }
  }

  Future<void> _loadRules() => _loadRulesInternal();

  /// 用户模型（D2）：模型面板只读列全部关系边（最近被强化者在前）。
  /// 来源事件跳转待事件详情视图存在后接入（如实遗留，见 roadmap D2）。
  Future<void> _loadUserModel() async {
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final relations = await repo.listRelations();
      // 情绪标注读取失败不拖垮关系边展示（D5：陪伴面拉取独立降级）。
      List<api.EventEmotionDto> emotions;
      try {
        emotions = await repo.listEventEmotions();
      } catch (e) {
        debugPrint('loadEventEmotions failed: $e');
        emotions = const [];
      }
      if (!mounted) return;
      setState(() {
        _userModelRelations = relations;
        _userModelEmotions = emotions;
        _userModelLoading = false;
      });
    } catch (e) {
      debugPrint('loadUserModel failed: $e');
      if (!mounted) return;
      setState(() => _userModelLoading = false);
    }
  }

  Future<void> _deleteEmotion(api.EventEmotionDto item) async {
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.deleteEventEmotion(
        id: item.id,
        target: item.target,
        feeling: item.feeling,
      );
      if (!mounted) return;
      setState(() => _userModelEmotions.remove(item));
    } catch (e) {
      if (!mounted) return;
      FeedbackToast.of(context).show(
        SnackBar(
          content: AppErrorMessage(
            action: context.l10n.load,
            error: _settingsFailure(
              context.l10n.l6DeleteEmotionAnnotationa51b5,
              e,
            ),
          ),
        ),
      );
    }
  }

  Future<void> _deleteRelation(Relation rel) async {
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.deleteRelation(rel.id);
      if (!mounted) return;
      setState(() => _userModelRelations.removeWhere((r) => r.id == rel.id));
    } catch (e) {
      if (!mounted) return;
      FeedbackToast.of(context).show(
        SnackBar(
          content: AppErrorMessage(
            action: context.l10n.load,
            error: _settingsFailure(context.l10n.l6DeleteRelationship16bbd, e),
          ),
        ),
      );
    }
  }

  /// 置信条（1..5）：点串联，视觉锚定「来源多样才强化」的语义。
  Widget _buildConfidenceDots(int confidence) {
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        for (var i = 1; i <= 5; i++)
          Container(
            width: 6,
            height: 6,
            margin: const EdgeInsets.only(left: 2),
            decoration: BoxDecoration(
              shape: BoxShape.circle,
              color: i <= confidence
                  ? AppTheme.accentPrimary
                  : AppTheme.surface3,
            ),
          ),
      ],
    );
  }

  Widget _buildUserModelContent() {
    final dark = Theme.of(context).brightness == Brightness.dark;
    if (_userModelLoading) {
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
    if (_userModelRelations.isEmpty && _userModelEmotions.isEmpty) {
      return Text(
        context.l10n.l6NoRelationshipsOrEmotionAnnotationsYetbecb5,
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
        for (var i = 0; i < _userModelRelations.length; i++) ...[
          if (i > 0) const SizedBox(height: 8),
          _buildRelationCard(_userModelRelations[i], dark),
        ],
        // ── 情绪标注（D5）：文本无数值，跨维度独立，用户可删 ──
        if (_userModelEmotions.isNotEmpty) ...[
          const SizedBox(height: 16),
          Row(
            children: [
              Icon(
                Icons.mood_outlined,
                size: DesignTokens.iconMicro,
                color: AppTheme.textSecondary,
              ),
              const SizedBox(width: 6),
              Text(
                context.l10n.l6EmotionAnnotationsab8ab,
                style: TextStyle(
                  color: AppTheme.textSecondary,
                  fontSize: TypographyTokens.secondary,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ],
          ),
          const SizedBox(height: 8),
          for (final (i, item) in _userModelEmotions.indexed) ...[
            if (i > 0) const SizedBox(height: 8),
            Container(
              padding: const EdgeInsets.fromLTRB(14, 10, 8, 10),
              decoration: BoxDecoration(
                color: AppTheme.surface2.withValues(alpha: dark ? 0.85 : 1.0),
                borderRadius: BorderRadius.circular(12),
                border: DesignTokens.hairlineBorder(dark),
              ),
              child: Row(
                children: [
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          item.target == null || item.target!.isEmpty
                              ? context.l10n.l6AboutThisEventbc042
                              : context.l10n.l6AboutArg0171b0(
                                  (item.target).toString(),
                                ),
                          style: TextStyle(
                            color: AppTheme.textPrimary,
                            fontSize: TypographyTokens.body,
                            fontWeight: FontWeight.w500,
                            height: 1.4,
                          ),
                        ),
                        const SizedBox(height: 4),
                        Text(
                          '${item.feeling} · ${DateFormat('MM-dd HH:mm').format(DateTime.tryParse(item.recordedAt)?.toLocal() ?? DateTime.now())}',
                          style: TextStyle(
                            color: AppTheme.textSecondary,
                            fontSize: TypographyTokens.secondary,
                          ),
                        ),
                      ],
                    ),
                  ),
                  IconButton(
                    icon: const Icon(Icons.delete_outline, size: 18),
                    color: AppTheme.textTertiary,
                    tooltip: context
                        .l10n
                        .l6DeleteThisEmotionAnnotationPreserveOriginal8d148,
                    onPressed: () => _deleteEmotion(item),
                  ),
                ],
              ),
            ),
          ],
        ],
        // ── 维度全集收口（D5）：其余维度按 D0 映射以知识库页承载 ──
        const SizedBox(height: 12),
        Text(
          context
              .l10n
              .l6OtherDimensionsCommitmentsReflectionPaceBoundaries873e8,
          style: TextStyle(
            color: AppTheme.textTertiary,
            fontSize: TypographyTokens.micro,
            height: 1.5,
          ),
        ),
      ],
    );
  }

  Widget _buildRelationCard(Relation rel, bool dark) {
    Widget entityChip(String slug, String kind) {
      final isPerson = kind == 'person' || slug.startsWith('person/');
      return Container(
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
        decoration: BoxDecoration(
          color: AppTheme.surface3.withValues(alpha: 0.75),
          borderRadius: BorderRadius.circular(6),
          border: DesignTokens.hairlineBorder(dark),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(
              isPerson ? Icons.person_outline : Icons.article_outlined,
              size: 12,
              color: AppTheme.textSecondary,
            ),
            const SizedBox(width: 5),
            Flexible(
              child: Text(
                slug,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(
                  fontSize: 13,
                  fontWeight: FontWeight.w500,
                  color: AppTheme.textPrimary,
                ),
              ),
            ),
          ],
        ),
      );
    }

    return Container(
      padding: const EdgeInsets.fromLTRB(14, 12, 8, 12),
      decoration: BoxDecoration(
        color: AppTheme.surface2.withValues(alpha: dark ? 0.85 : 1.0),
        borderRadius: BorderRadius.circular(12),
        border: DesignTokens.hairlineBorder(dark),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.center,
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    entityChip(rel.fromSlug, rel.fromKind),
                    Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 7,
                        vertical: 2,
                      ),
                      decoration: BoxDecoration(
                        color: AppTheme.accentPrimary.withValues(
                          alpha: dark ? 0.14 : 0.10,
                        ),
                        borderRadius: BorderRadius.circular(6),
                      ),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Text(
                            rel.relation,
                            style: TextStyle(
                              fontSize: TypographyTokens.secondary,
                              fontWeight: FontWeight.w600,
                              color: AppTheme.accentPrimary,
                            ),
                          ),
                          const SizedBox(width: 3),
                          Icon(
                            Icons.arrow_forward,
                            size: 11,
                            color: AppTheme.accentPrimary,
                          ),
                        ],
                      ),
                    ),
                    entityChip(rel.toSlug, rel.toKind),
                  ],
                ),
                const SizedBox(height: 8),
                Row(
                  children: [
                    _buildConfidenceDots(rel.confidence),
                    const SizedBox(width: 8),
                    Flexible(
                      child: Text(
                        context.l10n.l6LastArg0187f4(
                          DateFormat('MM-dd HH:mm').format(rel.lastSeenAt),
                        ),
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          color: AppTheme.textTertiary,
                          fontSize: TypographyTokens.micro,
                        ),
                      ),
                    ),
                  ],
                ),
                if (rel.note?.isNotEmpty ?? false)
                  Padding(
                    padding: const EdgeInsets.only(top: 6),
                    child: Text(
                      rel.note!,
                      style: TextStyle(
                        color: AppTheme.textSecondary,
                        fontSize: TypographyTokens.secondary,
                        height: 1.45,
                      ),
                    ),
                  ),
              ],
            ),
          ),
          const SizedBox(width: 4),
          IconButton(
            icon: const Icon(Icons.delete_outline, size: 18),
            color: AppTheme.textTertiary,
            tooltip: context
                .l10n
                .l6DeleteThisRelationshipPreserveOriginalRecord6cc81,
            onPressed: () => _deleteRelation(rel),
          ),
        ],
      ),
    );
  }

  Future<void> _loadRulesInternal() async {
    // 提醒偏好与最近提醒独立于规则列表：读失败不拖垮规则库展示。
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final mode = await repo.getRuleTriggerMode();
      final hits = await repo.listRecentRuleHits(limit: 8);
      // 对话影子命中独立读：失败只损失审查面展示，不影响规则列表。
      final chatHits = await repo.listRecentChatRuleHits(limit: 20);
      if (!mounted) return;
      setState(() {
        _ruleTriggerMode = mode;
        _recentRuleHits = hits;
        _recentChatRuleHits = chatHits;
      });
    } catch (e) {
      debugPrint('loadRuleTrigger failed: $e');
    }
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final prefs = await repo.getCompanionPrefs();
      if (!mounted) return;
      setState(() {
        _companionRevisitEnabled = prefs.revisitEnabled;
        _companionIntervalDays = prefs.revisitIntervalDays;
        _companionPrefsLoading = false;
      });
    } catch (e) {
      debugPrint('loadCompanionPrefs failed: $e');
      if (!mounted) return;
      setState(() => _companionPrefsLoading = false);
    }
    await _loadUserModel();
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final all = await repo.listRules();
      if (!mounted) return;
      setState(() {
        _rules = all.where((r) => r.isActive).toList();
        _rulesLoading = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _rulesLoading = false;
        _loadErrors[_secRules] = '$e';
      });
      debugPrint('loadRules failed: $e');
    }
  }

  /// 提醒偏好三态。默认 instant：预筛命中的规则经 LLM 判定后，高置信即时
}
