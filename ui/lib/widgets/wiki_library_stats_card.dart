import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../bridge/api.dart' as api;
import '../l10n/localization.dart';
import '../providers/knowledge_provider.dart';
import '../providers/wiki_provider.dart';
import '../theme/app_theme.dart';
import '../theme/design_tokens.dart';
import 'knowledge_workflows.dart';

/// 知识库首页「规模统计」卡片：默认展示总页数/字数摘要与分区、类型双饼图，支持点击收起。
class WikiLibraryStatsCard extends ConsumerStatefulWidget {
  const WikiLibraryStatsCard({super.key});

  @override
  ConsumerState<WikiLibraryStatsCard> createState() =>
      _WikiLibraryStatsCardState();
}

class _WikiLibraryStatsCardState extends ConsumerState<WikiLibraryStatsCard> {
  bool _expanded = true;

  @override
  Widget build(BuildContext context) {
    // 任一直接失效 wikiPagesProvider 的编辑/导入动作也同步刷新规模统计。
    ref.listen(wikiPagesProvider, (_, _) {
      ref.invalidate(wikiLibraryStatsProvider);
    });
    final statsAsync = ref.watch(wikiLibraryStatsProvider);
    final stats = statsAsync.value;
    if (stats == null) return const SizedBox.shrink();

    final active = stats.activePages.toInt();
    final imported = stats.importedPages.toInt();
    final insight = stats.insightPages.toInt();
    final network = stats.networkPages.toInt();
    final derivative = stats.derivativePages.toInt();
    final archived = stats.archivedPages.toInt();
    final incubating = stats.incubatingPages.toInt();
    final totalChars = stats.totalChars.toInt();

    if (active == 0 && derivative == 0 && archived == 0) {
      return const SizedBox.shrink();
    }

    final areaSlices = <_PieSlice>[
      _PieSlice(
        label: context.l10n.libraryImported,
        count: imported,
        color: AppTheme.accentPrimary,
      ),
      _PieSlice(
        label: context.l10n.libraryInsight,
        count: insight,
        color: AppTheme.success,
      ),
      _PieSlice(
        label: context.l10n.libraryNetwork,
        count: network,
        color: AppTheme.warning,
      ),
    ];

    final kindSlices = _buildKindSlices(context, stats.kindCounts);

    final summaryParts = <String>[
      if (incubating > 0) context.l10n.wikiStatsIncubating('$incubating'),
      if (derivative > 0) context.l10n.wikiStatsDerivatives('$derivative'),
      if (archived > 0) context.l10n.wikiStatsArchived('$archived'),
      if (totalChars > 0) _formatCharCount(context, totalChars),
    ];

    final isDark = Theme.of(context).brightness == Brightness.dark;
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 10, 16, 0),
      child: Material(
        color: AppTheme.surface1,
        borderRadius: BorderRadius.circular(10),
        child: InkWell(
          onTap: () => setState(() => _expanded = !_expanded),
          borderRadius: BorderRadius.circular(10),
          hoverColor: AppTheme.surface2,
          child: Container(
            padding: const EdgeInsets.fromLTRB(14, 10, 14, 10),
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(10),
              border: DesignTokens.hairlineBorder(isDark),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Icon(
                      Icons.pie_chart_rounded,
                      size: DesignTokens.iconMicro,
                      color: AppTheme.accentInk,
                    ),
                    const SizedBox(width: 8),
                    Text(
                      context.l10n.wikiStatsTitle,
                      style: TextStyle(
                        fontSize: TypographyTokens.secondary,
                        fontWeight: FontWeight.w600,
                        color: AppTheme.textPrimary,
                      ),
                    ),
                    const SizedBox(width: 8),
                    Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 7,
                        vertical: 1.5,
                      ),
                      decoration: BoxDecoration(
                        color: AppTheme.surface3,
                        borderRadius: BorderRadius.circular(10),
                      ),
                      child: Text(
                        context.l10n.wikiStatsPages('$active'),
                        style: TextStyle(
                          fontSize: TypographyTokens.micro,
                          fontWeight: FontWeight.w600,
                          color: AppTheme.textPrimary,
                          fontFeatures: const [FontFeature.tabularFigures()],
                        ),
                      ),
                    ),
                    if (summaryParts.isNotEmpty) ...[
                      const SizedBox(width: 10),
                      Expanded(
                        child: Text(
                          summaryParts.join(' · '),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          textAlign: TextAlign.end,
                          style: TextStyle(
                            fontSize: TypographyTokens.micro,
                            color: AppTheme.textTertiary,
                            fontFeatures: const [FontFeature.tabularFigures()],
                          ),
                        ),
                      ),
                    ] else
                      const Spacer(),
                    const SizedBox(width: 6),
                    Tooltip(
                      message: _expanded
                          ? context.l10n.wikiStatsCollapse
                          : context.l10n.wikiStatsExpand,
                      child: Icon(
                        _expanded
                            ? Icons.expand_less_rounded
                            : Icons.expand_more_rounded,
                        size: DesignTokens.icon,
                        color: AppTheme.textTertiary,
                      ),
                    ),
                  ],
                ),
                if (_expanded && active > 0) ...[
                  const SizedBox(height: 10),
                  Divider(height: 1, color: AppTheme.surface3),
                  const SizedBox(height: 10),
                  LayoutBuilder(
                    builder: (context, constraints) {
                      final narrow = constraints.maxWidth < 540;
                      final areaPie = _PieChartSection(
                        title: context.l10n.wikiStatsPartitionTitle,
                        total: active,
                        slices: areaSlices,
                      );
                      final kindPie = kindSlices.isEmpty
                          ? null
                          : _PieChartSection(
                              title: context.l10n.wikiStatsKindTitle,
                              total: active,
                              slices: kindSlices,
                            );
                      if (narrow || kindPie == null) {
                        return Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            areaPie,
                            if (kindPie != null) ...[
                              const SizedBox(height: 12),
                              kindPie,
                            ],
                          ],
                        );
                      }
                      return Row(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Expanded(child: areaPie),
                          Container(
                            width: 1,
                            height: 88,
                            margin: const EdgeInsets.symmetric(horizontal: 14),
                            color: AppTheme.surface3,
                          ),
                          Expanded(child: kindPie),
                        ],
                      );
                    },
                  ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }

  List<_PieSlice> _buildKindSlices(
    BuildContext context,
    List<api.WikiKindCountDto> raw,
  ) {
    final palette = <Color>[
      AppTheme.accentPrimary,
      AppTheme.success,
      AppTheme.warning,
      const Color(0xFF38BDF8),
      const Color(0xFFA78BFA),
      AppTheme.textSecondary,
    ];
    const maxVisible = 6;
    if (raw.length <= maxVisible) {
      return [
        for (var i = 0; i < raw.length; i++)
          _PieSlice(
            label: libraryKindLabel(context, raw[i].kind),
            count: raw[i].count.toInt(),
            color: palette[i % palette.length],
          ),
      ];
    }
    final slices = <_PieSlice>[
      for (var i = 0; i < maxVisible - 1; i++)
        _PieSlice(
          label: libraryKindLabel(context, raw[i].kind),
          count: raw[i].count.toInt(),
          color: palette[i % palette.length],
        ),
    ];
    final restCount = raw
        .skip(maxVisible - 1)
        .fold<int>(0, (sum, item) => sum + item.count.toInt());
    if (restCount > 0) {
      slices.add(
        _PieSlice(
          label: context.l10n.wikiStatsOtherKinds,
          count: restCount,
          color: palette[(maxVisible - 1) % palette.length],
        ),
      );
    }
    return slices;
  }

  String _formatCharCount(BuildContext context, int totalChars) {
    final isZh = context.l10n.localeName.startsWith('zh');
    if (isZh && totalChars >= 10000) {
      return context.l10n.wikiStatsCompactChars(
        (totalChars / 10000).toStringAsFixed(1),
      );
    }
    if (!isZh && totalChars >= 1000) {
      final k = totalChars >= 10000
          ? (totalChars / 1000).toStringAsFixed(0)
          : (totalChars / 1000).toStringAsFixed(1);
      return context.l10n.wikiStatsCompactChars(k);
    }
    return context.l10n.wikiStatsExactChars('$totalChars');
  }
}

class _PieSlice {
  final String label;
  final int count;
  final Color color;

  const _PieSlice({
    required this.label,
    required this.count,
    required this.color,
  });
}

class _PieChartSection extends StatelessWidget {
  final String title;
  final int total;
  final List<_PieSlice> slices;

  const _PieChartSection({
    required this.title,
    required this.total,
    required this.slices,
  });

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          title,
          style: TextStyle(
            fontSize: TypographyTokens.secondary,
            fontWeight: FontWeight.w600,
            color: AppTheme.textSecondary,
          ),
        ),
        const SizedBox(height: 8),
        Row(
          crossAxisAlignment: CrossAxisAlignment.center,
          children: [
            SizedBox(
              width: 76,
              height: 76,
              child: CustomPaint(
                size: const Size.square(76),
                painter: _PieChartPainter(
                  slices: slices,
                  trackColor: AppTheme.surface3,
                  dividerColor: AppTheme.surface1,
                ),
              ),
            ),
            const SizedBox(width: 14),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                mainAxisSize: MainAxisSize.min,
                children: [
                  for (final slice in slices)
                    Padding(
                      padding: const EdgeInsets.only(bottom: 4),
                      child: Row(
                        children: [
                          Container(
                            width: 7,
                            height: 7,
                            decoration: BoxDecoration(
                              color: slice.color,
                              shape: BoxShape.circle,
                            ),
                          ),
                          const SizedBox(width: 6),
                          Expanded(
                            child: Text(
                              slice.label,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: TextStyle(
                                fontSize: TypographyTokens.micro,
                                color: AppTheme.textSecondary,
                              ),
                            ),
                          ),
                          const SizedBox(width: 6),
                          Text(
                            '${slice.count} (${total > 0 ? (slice.count * 100 / total).round() : 0}%)',
                            style: TextStyle(
                              fontSize: TypographyTokens.micro,
                              color: AppTheme.textTertiary,
                              fontFeatures: const [
                                FontFeature.tabularFigures(),
                              ],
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
      ],
    );
  }
}

class _PieChartPainter extends CustomPainter {
  final List<_PieSlice> slices;
  final Color trackColor;
  final Color dividerColor;

  const _PieChartPainter({
    required this.slices,
    required this.trackColor,
    required this.dividerColor,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final center = size.center(Offset.zero);
    final radius = math.min(size.width, size.height) / 2;
    final rect = Rect.fromCircle(center: center, radius: radius);

    final nonZero = slices.where((s) => s.count > 0).toList();
    final total = nonZero.fold<int>(0, (sum, s) => sum + s.count);
    if (total <= 0) {
      canvas.drawCircle(center, radius, Paint()..color = trackColor);
      return;
    }

    if (nonZero.length == 1) {
      canvas.drawCircle(center, radius, Paint()..color = nonZero.first.color);
      return;
    }

    var startAngle = -math.pi / 2;
    for (final slice in nonZero) {
      final sweep = math.pi * 2 * (slice.count / total);
      if (sweep > 0) {
        canvas.drawArc(
          rect,
          startAngle,
          sweep,
          true,
          Paint()
            ..color = slice.color
            ..style = PaintingStyle.fill,
        );
      }
      startAngle += sweep;
    }

    // 在扇区接缝处绘制细分隔线，避免相邻扇区粘连。
    final dividerPaint = Paint()
      ..color = dividerColor
      ..strokeWidth = 1.5
      ..style = PaintingStyle.stroke;
    startAngle = -math.pi / 2;
    for (final slice in nonZero) {
      final end = Offset(
        center.dx + radius * math.cos(startAngle),
        center.dy + radius * math.sin(startAngle),
      );
      canvas.drawLine(center, end, dividerPaint);
      startAngle += math.pi * 2 * (slice.count / total);
    }
  }

  @override
  bool shouldRepaint(_PieChartPainter old) =>
      old.trackColor != trackColor ||
      old.dividerColor != dividerColor ||
      old.slices.length != slices.length ||
      [
        for (var i = 0; i < slices.length; i++)
          slices[i].count != old.slices[i].count ||
              slices[i].color != old.slices[i].color,
      ].any((changed) => changed);
}
