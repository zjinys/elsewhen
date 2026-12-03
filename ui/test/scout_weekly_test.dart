import 'package:elsewhen_ui/bridge/api.dart' as api;
import 'package:elsewhen_ui/models/settings.dart' show AppThemePreset;
import 'package:elsewhen_ui/providers/scout_provider.dart';
import 'package:elsewhen_ui/providers/scout_research_provider.dart';
import 'package:elsewhen_ui/theme/app_theme.dart';
import 'package:elsewhen_ui/widgets/scout_view.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/localizations.dart';

/// 周报工作区：统计始终可读，AI 判断可缺席且明确标注为生成内容。
Map<String, dynamic> report({
  String weekEnd = '2026-11-22',
  String status = 'judged',
  bool comparable = true,
  Map<String, dynamic>? judgement,
}) => {
  'week_end': weekEnd,
  'status': status,
  'judgement': judgement,
  'stats': {
    'previous_comparable': comparable,
    'totals': {'findings': 5, 'bucketed': 4},
    'buckets': [
      {
        'key': 'github:agents',
        'label': 'agents',
        'platform': 'github',
        'current': {'items': 3, 'new': 2, 'changed': 1, 'gone': 0},
        'previous': {'items': 1, 'new': 1, 'changed': 0, 'gone': 0},
        'metrics': {'stargazers_count': 340.0},
        'evidence': [
          {
            'id': 12,
            'kind': 'changed',
            'title': 'a/agent-old',
            'source_id': 'github-newcomers',
            'metrics': {'stargazers_count': 340.0},
          },
          {
            'id': 10,
            'kind': 'new',
            'title': 'a/agent-one',
            'source_id': 'github-newcomers',
            'metrics': <String, dynamic>{},
          },
        ],
      },
    ],
  },
};

Future<ProviderContainer> pump(
  WidgetTester tester,
  List<Map<String, dynamic>> reports, {
  double width = 1100,
}) async {
  tester.view.physicalSize = Size(width, 900);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.resetPhysicalSize);
  addTearDown(tester.view.resetDevicePixelRatio);
  final theme = AppTheme.buildTheme(AppThemePreset.amber, Brightness.dark);
  AppTheme.apply(Brightness.dark, accent: const Color(0xFFE9A568));
  final container = ProviderContainer(
    overrides: [
      scoutRevisionProvider.overrideWithValue(0),
      scoutSettingsProvider.overrideWith(
        (ref) async => api.ScoutSettingsDto(
          baseUrl: 'https://example.test',
          pollIntervalMinutes: 30,
          enabled: true,
          hasToken: true,
        ),
      ),
      scoutWeeklyReportsProvider.overrideWith((ref) async => reports),
    ],
  );
  addTearDown(container.dispose);
  container.read(scoutWorkspaceProvider.notifier).set(ScoutWorkspace.weekly);
  await tester.pumpWidget(
    UncontrolledProviderScope(
      container: container,
      child: MaterialApp(
        theme: theme,
        locale: const Locale('zh'),
        localizationsDelegates: appTestDelegates(),
        supportedLocales: const [Locale('zh'), Locale('en')],
        home: const Scaffold(body: ScoutView()),
      ),
    ),
  );
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 50));
  return container;
}

void main() {
  testWidgets('判断带生成标注与覆盖说明，证据可回到原始动态', (tester) async {
    final container = await pump(tester, [
      report(
        judgement: {
          'verdicts': [
            {
              'bucket': 'github:agents',
              'verdict': 'heating',
              'reason': '本周 3 个项目有变化，上周 1 个',
              'evidence': [12],
            },
          ],
          'coverage': '只覆盖 GitHub 新项目榜',
        },
      ),
      report(weekEnd: '2026-11-15', status: 'pending'),
    ]);
    expect(find.text('这一周 5 条动态，4 条可按赛道归类'), findsOneWidget);
    expect(find.text('GitHub · agents'), findsOneWidget);
    expect(find.text('升温'), findsOneWidget);
    expect(find.text('本周 3 个项目有变化，上周 1 个'), findsOneWidget);
    expect(find.textContaining('由 AI 根据下面列出的动态归纳'), findsOneWidget);
    expect(find.text('未覆盖：只覆盖 GitHub 新项目榜'), findsOneWidget);
    expect(find.text('本周 3 个条目有动态 · 上周 1 个 · Star +340'), findsOneWidget);
    expect(find.text('a/agent-old · 有变化 · Star +340'), findsOneWidget);
    expect(find.text('a/agent-one · 首次发现'), findsOneWidget);
    // 更早的一周收起，只露标题。
    expect(find.textContaining('周报 · 11/9'), findsOneWidget);
    expect(find.text('判断还在生成，先显示统计。'), findsNothing);

    await tester.tap(find.text('a/agent-old · 有变化 · Star +340'));
    await tester.pump();
    expect(container.read(scoutWorkspaceProvider), ScoutWorkspace.activity);
    expect(container.read(scoutSourceFilterProvider), 'github-newcomers');
  });

  testWidgets('判断缺席或上周不可比时仍显示统计并说明原因', (tester) async {
    await pump(tester, [report(status: 'unavailable', comparable: false)]);
    expect(find.text('这一周没能生成判断，只显示统计。'), findsOneWidget);
    expect(find.textContaining('上一周的本机数据不完整'), findsOneWidget);
    expect(find.text('GitHub · agents'), findsOneWidget);
    expect(find.text('升温'), findsNothing);
    expect(find.textContaining('由 AI 根据'), findsNothing);
  });

  testWidgets('没有周报时说明生成条件，窄屏四个入口不溢出', (tester) async {
    await pump(tester, [], width: 360);
    expect(find.textContaining('每周一 08:00 后'), findsOneWidget);
    expect(find.text('周报'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });
}
