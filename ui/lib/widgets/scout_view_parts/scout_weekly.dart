part of '../scout_view.dart';

/// 周报：本机对已同步动态做的确定性分桶统计，加上可缺席的 AI 升温／降温
/// 判断。统计不依赖模型；判断是生成内容，界面上明确标注其性质与覆盖范围。
class ScoutWeeklyPane extends ConsumerWidget {
  const ScoutWeeklyPane({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    return ref
        .watch(scoutWeeklyReportsProvider)
        .when(
          loading: () => const Center(child: CircularProgressIndicator()),
          error: (e, _) => _ScoutMessage(
            text: context.errorMessage(context.l10n.scoutWeekly, e, log: false),
          ),
          data: (reports) => reports.isEmpty
              ? Center(
                  child: Padding(
                    padding: const EdgeInsets.all(24),
                    child: Text(
                      context.l10n.scoutWeeklyEmpty,
                      textAlign: TextAlign.center,
                      style: TextStyle(
                        fontSize: 14,
                        color: AppTheme.textSecondary,
                      ),
                    ),
                  ),
                )
              : ListView.separated(
                  padding: const EdgeInsets.all(AppTheme.space4),
                  itemCount: reports.length,
                  separatorBuilder: (_, _) =>
                      const SizedBox(height: AppTheme.space3),
                  itemBuilder: (context, i) =>
                      _ScoutWeeklyReport(report: reports[i], latest: i == 0),
                ),
        );
  }
}

int _weeklyInt(dynamic value) => value is num ? value.toInt() : 0;

class _ScoutWeeklyReport extends StatelessWidget {
  const _ScoutWeeklyReport({required this.report, required this.latest});

  final Map<String, dynamic> report;
  final bool latest;

  @override
  Widget build(BuildContext context) {
    final stats = report['stats'] as Map? ?? const {};
    final totals = stats['totals'] as Map? ?? const {};
    final judgement = report['judgement'] as Map?;
    final verdicts = {
      for (final v in (judgement?['verdicts'] as List? ?? []).whereType<Map>())
        '${v['bucket']}': v,
    };
    final buckets = (stats['buckets'] as List? ?? []).whereType<Map>().toList();
    final coverage = '${judgement?['coverage'] ?? ''}'.trim();
    final end = DateTime.tryParse('${report['week_end']}');
    final day = DateFormat.Md(context.l10n.localeName);
    final title = end == null
        ? '${report['week_end']}'
        : '${day.format(end.subtract(const Duration(days: 6)))} – ${day.format(end)}';
    final note = TextStyle(
      fontSize: TypographyTokens.secondary,
      color: AppTheme.textSecondary,
      height: 1.4,
    );
    final body = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          context.l10n.scoutWeeklyTotals(
            _weeklyInt(totals['findings']),
            _weeklyInt(totals['bucketed']),
          ),
          style: note,
        ),
        if (buckets.isEmpty)
          Text(context.l10n.scoutWeeklyNoTracks, style: note)
        else if (report['status'] == 'pending')
          Text(context.l10n.scoutWeeklyPending, style: note)
        else if (report['status'] == 'unavailable')
          Text(context.l10n.scoutWeeklyUnavailable, style: note)
        else if (verdicts.isNotEmpty)
          Text(context.l10n.scoutWeeklyGenerated, style: note),
        if (buckets.isNotEmpty && stats['previous_comparable'] != true)
          Text(context.l10n.scoutWeeklyNotComparable, style: note),
        for (final bucket in buckets)
          _ScoutWeeklyBucket(
            bucket: bucket,
            verdict: verdicts['${bucket['key']}'],
          ),
        if (coverage.isNotEmpty)
          Padding(
            padding: const EdgeInsets.only(top: AppTheme.space3),
            child: Text(
              context.l10n.scoutWeeklyCoverage(coverage),
              style: note,
            ),
          ),
      ],
    );
    final heading = Text(
      '${context.l10n.scoutWeekly} · $title',
      style: TextStyle(
        fontSize: latest ? TypographyTokens.title : TypographyTokens.body,
        fontWeight: FontWeight.w600,
        color: AppTheme.textPrimary,
      ),
    );
    // 用 Material 作为卡片实体背景层，避免 InkWell 水波纹被带底色的 Container 遮挡。
    return Material(
      color: AppTheme.surface1,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(AppTheme.radiusMedium),
        side: BorderSide(color: AppTheme.surface3),
      ),
      clipBehavior: Clip.antiAlias,
      child: latest
          ? Padding(
              padding: const EdgeInsets.all(AppTheme.space4),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [heading, const SizedBox(height: 6), body],
              ),
            )
          : Theme(
              data: Theme.of(
                context,
              ).copyWith(dividerColor: Colors.transparent),
              child: ExpansionTile(
                title: heading,
                expandedCrossAxisAlignment: CrossAxisAlignment.start,
                childrenPadding: const EdgeInsets.fromLTRB(
                  AppTheme.space4,
                  0,
                  AppTheme.space4,
                  AppTheme.space4,
                ),
                children: [body],
              ),
            ),
    );
  }
}

class _ScoutWeeklyBucket extends ConsumerWidget {
  const _ScoutWeeklyBucket({required this.bucket, required this.verdict});

  final Map bucket;
  final Map? verdict;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final platform = switch (bucket['platform']) {
      'github' => 'GitHub',
      'appstore' => 'App Store',
      'gumroad' => 'Gumroad',
      'producthunt' => 'Product Hunt',
      final other => '$other',
    };
    final (label, color) = switch (verdict?['verdict']) {
      'heating' => (context.l10n.scoutWeeklyHeating, AppTheme.warning),
      'cooling' => (context.l10n.scoutWeeklyCooling, AppTheme.accentInk),
      'flat' => (context.l10n.scoutWeeklyFlat, AppTheme.textTertiary),
      _ => (null, AppTheme.textTertiary),
    };
    final cited = (verdict?['evidence'] as List? ?? []).toSet();
    final evidence = (bucket['evidence'] as List? ?? [])
        .whereType<Map>()
        .toList();
    // 判断引用的条目排在前面；其余条目仍然列出，统计不因判断缺席而隐藏。
    evidence.sort(
      (a, b) =>
          (cited.contains(b['id']) ? 1 : 0) - (cited.contains(a['id']) ? 1 : 0),
    );
    final current = bucket['current'] as Map? ?? const {};
    final previous = bucket['previous'] as Map? ?? const {};
    final change = _weeklyMetrics(context, bucket['metrics'] as Map? ?? {});
    return Padding(
      padding: const EdgeInsets.only(top: 14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Wrap(
            spacing: AppTheme.space2,
            runSpacing: AppTheme.space1,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              Text(
                '$platform · ${bucket['label']}',
                style: TextStyle(
                  fontSize: TypographyTokens.body,
                  fontWeight: FontWeight.w600,
                  color: AppTheme.textPrimary,
                ),
              ),
              if (label != null)
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: AppTheme.space2,
                    vertical: 2,
                  ),
                  decoration: BoxDecoration(
                    color: color.withValues(alpha: .14),
                    borderRadius: BorderRadius.circular(AppTheme.radiusFull),
                  ),
                  child: Text(
                    label,
                    style: TextStyle(
                      fontSize: TypographyTokens.micro,
                      fontWeight: FontWeight.w600,
                      color: color,
                    ),
                  ),
                ),
            ],
          ),
          const SizedBox(height: 2),
          Text(
            [
              context.l10n.scoutWeeklyCounts(
                _weeklyInt(current['items']),
                _weeklyInt(previous['items']),
              ),
              if (change.isNotEmpty) change,
            ].join(' · '),
            style: TextStyle(
              fontSize: TypographyTokens.secondary,
              color: AppTheme.textTertiary,
            ),
          ),
          if ('${verdict?['reason'] ?? ''}'.trim().isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(top: AppTheme.space1),
              child: Text(
                '${verdict!['reason']}'.trim(),
                style: TextStyle(
                  fontSize: TypographyTokens.body,
                  color: AppTheme.textPrimary,
                  height: 1.45,
                ),
              ),
            ),
          for (final item in evidence)
            InkWell(
              // 回到该来源的原始动态核对这条记录。
              onTap: () {
                ref
                    .read(scoutSourceFilterProvider.notifier)
                    .set('${item['source_id']}');
                ref
                    .read(scoutWorkspaceProvider.notifier)
                    .set(ScoutWorkspace.activity);
              },
              child: Padding(
                padding: const EdgeInsets.symmetric(vertical: 3),
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Padding(
                      padding: const EdgeInsets.only(top: 6, right: 8),
                      child: Container(
                        width: 6,
                        height: 6,
                        decoration: BoxDecoration(
                          color: cited.contains(item['id'])
                              ? color
                              : _kindColor('${item['kind']}'),
                          shape: BoxShape.circle,
                        ),
                      ),
                    ),
                    Expanded(
                      child: Text(
                        [
                          '${item['title']}',
                          _kindLabel(context, '${item['kind']}'),
                          _weeklyMetrics(
                            context,
                            item['metrics'] as Map? ?? {},
                          ),
                        ].where((s) => s.isNotEmpty).join(' · '),
                        style: TextStyle(
                          fontSize: TypographyTokens.secondary,
                          color: AppTheme.textSecondary,
                          height: 1.4,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
        ],
      ),
    );
  }
}

/// 指标变化的本地化呈现；数字全部来自确定性统计。
String _weeklyMetrics(BuildContext context, Map metrics) {
  String signed(num v) =>
      '${v > 0 ? '+' : ''}${v == v.roundToDouble() ? v.toInt() : v}';
  final parts = <String>[];
  for (final entry in metrics.entries) {
    final v = entry.value;
    if (v is! num || v == 0) continue;
    final text = switch (entry.key) {
      'stargazers_count' => '${context.l10n.scoutMetricStars} ${signed(v)}',
      'forks_count' => '${context.l10n.scoutMetricForks} ${signed(v)}',
      'rating_count' ||
      'ratings_count' => '${context.l10n.scoutMetricReviews} ${signed(v)}',
      'rank' =>
        v < 0
            ? context.l10n.scoutRankUp(-v.toInt())
            : context.l10n.scoutRankDown(v.toInt()),
      'price_changes' => context.l10n.scoutPriceSignals,
      _ => null,
    };
    if (text != null) parts.add(text);
  }
  return parts.join(' · ');
}
