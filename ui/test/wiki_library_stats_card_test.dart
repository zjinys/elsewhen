import 'package:elsewhen_ui/bridge/api.dart' as api;
import 'package:elsewhen_ui/providers/knowledge_provider.dart';
import 'package:elsewhen_ui/providers/wiki_provider.dart';
import 'package:elsewhen_ui/widgets/wiki_library_stats_card.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/localizations.dart';

class _StatsFakeRepo extends KnowledgeRepository {
  _StatsFakeRepo(this.stats);
  final api.WikiLibraryStatsDto stats;

  @override
  Future<api.WikiLibraryStatsDto> libraryStats() async => stats;
}

class _ErrorStatsFakeRepo extends KnowledgeRepository {
  @override
  Future<api.WikiLibraryStatsDto> libraryStats() async =>
      throw StateError('bridge not initialized');
}

Widget _wrap({
  required KnowledgeRepository repo,
  Locale locale = const Locale('zh'),
}) {
  return ProviderScope(
    key: ObjectKey((repo, locale)),
    overrides: [
      knowledgeRepositoryProvider.overrideWithValue(repo),
      wikiPagesProvider.overrideWith((ref) async => const []),
    ],
    child: MaterialApp(
      locale: locale,
      localizationsDelegates: appTestDelegates(),
      supportedLocales: const [Locale('zh'), Locale('en')],
      home: const Scaffold(
        body: SingleChildScrollView(child: WikiLibraryStatsCard()),
      ),
    ),
  );
}

void main() {
  testWidgets('renders area and kind pie charts by default and toggles collapse', (
    tester,
  ) async {
    const stats = api.WikiLibraryStatsDto(
      activePages: 120,
      importedPages: 60,
      insightPages: 36,
      networkPages: 24,
      derivativePages: 15,
      archivedPages: 8,
      incubatingPages: 12,
      totalChars: 485000,
      kindCounts: [
        api.WikiKindCountDto(kind: 'source', count: 50),
        api.WikiKindCountDto(kind: 'insight', count: 20),
        api.WikiKindCountDto(kind: 'person', count: 14),
        api.WikiKindCountDto(kind: 'method', count: 10),
        api.WikiKindCountDto(kind: 'decision', count: 8),
        api.WikiKindCountDto(kind: 'topic', count: 6),
        api.WikiKindCountDto(kind: 'case', count: 5),
        api.WikiKindCountDto(kind: 'principle', count: 4),
        api.WikiKindCountDto(kind: 'habit', count: 3),
      ],
    );

    await tester.pumpWidget(_wrap(repo: _StatsFakeRepo(stats)));
    await tester.pumpAndSettle();

    expect(find.text('知识库规模'), findsOneWidget);
    expect(find.text('120 页'), findsOneWidget);
    expect(find.textContaining('孵化中 12'), findsOneWidget);
    expect(find.textContaining('派生 15'), findsOneWidget);
    expect(find.textContaining('已归档 8'), findsOneWidget);
    expect(find.textContaining('约 48.5 万字'), findsOneWidget);

    // 默认直接展示分区饼图与类型饼图
    expect(find.text('分区占比'), findsOneWidget);
    expect(find.text('类型分布'), findsOneWidget);
    expect(find.text('素材库'), findsOneWidget);
    expect(find.text('60 (50%)'), findsOneWidget);
    expect(find.text('知识沉淀'), findsOneWidget);
    expect(find.text('36 (30%)'), findsOneWidget);
    expect(find.text('联系人与项目'), findsOneWidget);
    expect(find.text('24 (20%)'), findsOneWidget);
    // 超过 6 个类型时折叠尾项为「其他」(6 + 5 + 4 + 3 = 18, 15%)
    expect(find.text('其他'), findsOneWidget);
    expect(find.text('18 (15%)'), findsOneWidget);

    // 点击标题行可收起，再点可展开
    await tester.tap(find.text('知识库规模'));
    await tester.pumpAndSettle();
    expect(find.text('分区占比'), findsNothing);
    expect(find.text('类型分布'), findsNothing);

    await tester.tap(find.text('知识库规模'));
    await tester.pumpAndSettle();
    expect(find.text('分区占比'), findsOneWidget);
    expect(find.text('类型分布'), findsOneWidget);
  });

  testWidgets('supports English formatting and hides on empty or error', (
    tester,
  ) async {
    const empty = api.WikiLibraryStatsDto(
      activePages: 0,
      importedPages: 0,
      insightPages: 0,
      networkPages: 0,
      derivativePages: 0,
      archivedPages: 0,
      incubatingPages: 0,
      totalChars: 0,
      kindCounts: [],
    );

    await tester.pumpWidget(_wrap(repo: _StatsFakeRepo(empty)));
    await tester.pumpAndSettle();
    expect(find.text('知识库规模'), findsNothing);

    await tester.pumpWidget(_wrap(repo: _ErrorStatsFakeRepo()));
    await tester.pumpAndSettle();
    expect(find.text('知识库规模'), findsNothing);

    const enStats = api.WikiLibraryStatsDto(
      activePages: 10,
      importedPages: 5,
      insightPages: 3,
      networkPages: 2,
      derivativePages: 0,
      archivedPages: 0,
      incubatingPages: 0,
      totalChars: 12500,
      kindCounts: [api.WikiKindCountDto(kind: 'source', count: 5)],
    );
    await tester.pumpWidget(
      _wrap(repo: _StatsFakeRepo(enStats), locale: const Locale('en')),
    );
    await tester.pumpAndSettle();
    expect(find.text('Library scale'), findsOneWidget);
    expect(find.text('10 pages'), findsOneWidget);
    expect(find.textContaining('~13k chars'), findsOneWidget);
    expect(find.text('By area'), findsOneWidget);
    expect(find.text('By kind'), findsOneWidget);
  });
}
