import 'package:appflowy_editor/appflowy_editor.dart';
import 'package:elsewhen_ui/bridge/api.dart' show EntityFactDto;
import 'package:elsewhen_ui/bridge/rust_bridge_repository.dart';
import 'package:elsewhen_ui/l10n/localization.dart';
import 'package:elsewhen_ui/models/conversation.dart';
import 'package:elsewhen_ui/models/relation.dart';
import 'package:elsewhen_ui/models/wiki_page.dart';
import 'package:elsewhen_ui/providers/wiki_provider.dart';
import 'package:elsewhen_ui/widgets/left_sidebar.dart';
import 'package:elsewhen_ui/widgets/wiki_page_detail_view.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/localizations.dart';

WikiPage _makePage({
  required String slug,
  String kind = 'topic',
  String title = '测试知识页',
  String status = 'active',
  String area = 'insight',
  String? opinion,
}) {
  return WikiPage(
    id: 'id-$slug',
    slug: slug,
    kind: kind,
    title: title,
    summary: '摘要：$title',
    contentMd: '# $title\n\n正文内容。',
    tags: const ['tag-1'],
    sourceEventIds: const ['ev-1'],
    evidenceCount: 1,
    firstSeenAt: DateTime(2026, 1, 1),
    lastSeenAt: DateTime(2026, 1, 2),
    status: status,
    createdAt: DateTime(2026, 1, 1),
    updatedAt: DateTime(2026, 1, 2),
    area: area,
    opinion: opinion,
  );
}

WikiPageMeta _toMeta(WikiPage p) => WikiPageMeta(
  id: p.id,
  slug: p.slug,
  kind: p.kind,
  title: p.title,
  summary: p.summary,
  tags: p.tags,
  evidenceCount: p.evidenceCount,
  firstSeenAt: p.firstSeenAt,
  lastSeenAt: p.lastSeenAt,
  status: p.status,
  createdAt: p.createdAt,
  updatedAt: p.updatedAt,
  sourceUrl: p.sourceUrl,
  area: p.area,
  opinion: p.opinion,
);

class _FakeArchiveRepo extends RustBridgeRepository {
  _FakeArchiveRepo(List<WikiPage> initialPages)
    : _pages = {for (final p in initialPages) p.slug: p};

  final Map<String, WikiPage> _pages;
  int archiveCalls = 0;
  int unarchiveCalls = 0;
  int deleteCalls = 0;
  int listArchivedCalls = 0;

  @override
  Future<WikiPage?> getWikiPage(String slug) async => _pages[slug];

  @override
  Future<List<WikiPageMeta>> listWikiPageMetas({int? limit}) async =>
      _pages.values.map(_toMeta).toList();

  @override
  Future<List<WikiPageMeta>> listArchivedWikiPages({
    String? query,
    int? offset,
    int? limit,
  }) async {
    listArchivedCalls++;
    return _pages.values
        .where(
          (p) =>
              p.status == 'archived' &&
              p.opinion != 'reject' &&
              p.area != 'derivative',
        )
        .map(_toMeta)
        .toList();
  }

  @override
  Future<WikiPage> archiveWikiPage({required String slug}) async {
    archiveCalls++;
    final current = _pages[slug]!;
    final updated = _makePage(
      slug: current.slug,
      kind: current.kind,
      title: current.title,
      status: 'archived',
      area: current.area,
      opinion: current.opinion,
    );
    _pages[slug] = updated;
    return updated;
  }

  @override
  Future<WikiPage> unarchiveWikiPage({required String slug}) async {
    unarchiveCalls++;
    final current = _pages[slug]!;
    if (current.opinion == 'reject') {
      throw Exception('已被丢弃为负知识的页面不支持取消归档');
    }
    final updated = _makePage(
      slug: current.slug,
      kind: current.kind,
      title: current.title,
      status: current.kind == 'memo' ? 'confirmed' : 'active',
      area: current.area,
      opinion: current.opinion,
    );
    _pages[slug] = updated;
    return updated;
  }

  @override
  Future<bool> deleteWikiPage({required String slug}) async {
    deleteCalls++;
    return _pages.remove(slug) != null;
  }

  @override
  Future<List<WikiPage>> listWikiPages({String? kind, String? area}) async =>
      _pages.values.toList();

  @override
  Future<List<WikiPage>> listWikiPageDerivatives(String slug) async =>
      const [];

  @override
  Future<List<EntityFactDto>> listEntityFacts(
    String entityKind,
    String entitySlug,
  ) async => const [];

  @override
  Future<List<Relation>> listRelationsForPage(String slug) async => const [];

  @override
  Future<Conversation> ensureWikiPageChat(String pageSlug) async => Conversation(
    id: 'conv-$pageSlug',
    createdAt: DateTime(2026, 1, 1),
    updatedAt: DateTime(2026, 1, 1),
    messageCount: 0,
    wikiPageSlug: pageSlug,
  );

  @override
  Future<List<Message>> listMessages(String conversationId) async => const [];
}

Future<ProviderContainer> _pumpDetailPage(
  WidgetTester tester,
  _FakeArchiveRepo repo,
  WikiPage page,
) async {
  final container = ProviderContainer(
    overrides: [storageRepositoryProvider.overrideWithValue(repo)],
  );
  container.read(wikiOpenTabsProvider.notifier).set([
    const ImportTabEntry(),
    PageTabEntry(slug: page.slug, title: page.title),
  ]);
  container.read(wikiActiveTabIdProvider.notifier).set('page-${page.slug}');
  addTearDown(container.dispose);

  tester.view.physicalSize = const Size(1600, 1400);
  tester.view.devicePixelRatio = 1.0;
  addTearDown(tester.view.reset);

  await tester.pumpWidget(
    UncontrolledProviderScope(
      container: container,
      child: const MaterialApp(
        locale: Locale('zh'),
        supportedLocales: AppLocalizations.supportedLocales,
        localizationsDelegates: [
          ...appTestLocalizationDelegates,
          AppFlowyEditorLocalizations.delegate,
        ],
        home: Scaffold(body: WikiPageDetailView()),
      ),
    ),
  );
  await tester.pump();
  await tester.pumpAndSettle();
  return container;
}

void main() {
  testWidgets('detail page can archive active page and unarchive it back', (
    tester,
  ) async {
    final topic = _makePage(slug: 'topic/focus', title: '深度工作主题');
    final repo = _FakeArchiveRepo([topic]);
    await _pumpDetailPage(tester, repo, topic);

    expect(find.text('归档'), findsOneWidget);
    expect(find.text('永久删除'), findsNothing);
    expect(find.text('取消归档'), findsNothing);

    await tester.tap(find.text('归档'));
    await tester.pumpAndSettle();
    expect(find.text('归档此知识页？'), findsOneWidget);

    await tester.tap(find.text('归档').last);
    await tester.pumpAndSettle();

    expect(repo.archiveCalls, 1);
    expect(find.textContaining('此页已归档'), findsOneWidget);
    expect(find.text('取消归档'), findsOneWidget);
    expect(find.text('永久删除'), findsOneWidget);

    await tester.tap(find.text('取消归档'));
    await tester.pumpAndSettle();

    expect(repo.unarchiveCalls, 1);
    expect(find.textContaining('此页已归档'), findsNothing);
    expect(find.text('归档'), findsOneWidget);
    expect(find.text('永久删除'), findsNothing);
  });

  testWidgets('source page can be archived while derivative page cannot', (
    tester,
  ) async {
    final source = _makePage(
      slug: 'source/a',
      kind: 'source',
      title: '外部素材页',
      area: 'imported',
    );
    final derivative = _makePage(
      slug: 'deriv/a',
      kind: 'topic',
      title: '加工派生页',
      area: 'derivative',
    );

    final repo1 = _FakeArchiveRepo([source]);
    await _pumpDetailPage(tester, repo1, source);
    expect(find.text('归档'), findsOneWidget);
    expect(find.text('永久删除'), findsNothing);

    await tester.tap(find.text('归档'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('归档').last);
    await tester.pumpAndSettle();
    expect(find.text('取消归档'), findsOneWidget);
    // 素材页归档后仍保持不可物理删除
    expect(find.text('永久删除'), findsNothing);

    // 可编辑页归档后可在横幅内二次确认永久删除
    final editableArchived = _makePage(
      slug: 'topic/trash',
      title: '可删已归档页',
      status: 'archived',
    );
    final repoDelete = _FakeArchiveRepo([editableArchived]);
    final deleteContainer = await _pumpDetailPage(
      tester,
      repoDelete,
      editableArchived,
    );
    await tester.tap(find.text('永久删除'));
    await tester.pumpAndSettle();
    expect(find.text('永久删除页面？'), findsOneWidget);
    await tester.tap(find.text('删除'));
    await tester.pumpAndSettle();
    expect(repoDelete.deleteCalls, 1);
    expect(deleteContainer.read(wikiActiveTabIdProvider), 'import');

    final repo2 = _FakeArchiveRepo([derivative]);
    await _pumpDetailPage(tester, repo2, derivative);
    expect(find.text('归档'), findsNothing);
    expect(find.text('永久删除'), findsNothing);
  });

  testWidgets('rejected archived page stays read-only without restore action', (
    tester,
  ) async {
    final rejected = _makePage(
      slug: 'source/rejected',
      kind: 'source',
      title: '负知识页',
      status: 'archived',
      area: 'imported',
      opinion: 'reject',
    );
    final repo = _FakeArchiveRepo([rejected]);
    await _pumpDetailPage(tester, repo, rejected);

    expect(find.text('此页已被丢弃为负知识，仅作只读归档保留。'), findsOneWidget);
    expect(find.text('取消归档'), findsNothing);
    expect(find.text('归档'), findsNothing);
  });

  testWidgets(
    'sidebar archived tile lazy-loads archived pages, opens tab, and restores',
    (tester) async {
      final archived = _makePage(
        slug: 'topic/old-notes',
        title: '旧项目总结',
        status: 'archived',
      );
      final rejected = _makePage(
        slug: 'source/rejected-noise',
        kind: 'source',
        title: '被拒噪音',
        status: 'archived',
        area: 'imported',
        opinion: 'reject',
      );
      final repo = _FakeArchiveRepo([archived, rejected]);

      final container = ProviderContainer(
        overrides: [storageRepositoryProvider.overrideWithValue(repo)],
      );
      container.read(sidebarTabProvider.notifier).set(SidebarTab.wiki);
      addTearDown(container.dispose);

      tester.view.physicalSize = const Size(1200, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: const MaterialApp(
            locale: Locale('zh'),
            supportedLocales: AppLocalizations.supportedLocales,
            localizationsDelegates: appTestLocalizationDelegates,
            home: Scaffold(body: SizedBox(width: 280, child: LeftSidebar())),
          ),
        ),
      );
      await tester.pumpAndSettle();

      // 未展开时不查归档接口
      expect(repo.listArchivedCalls, 0);
      expect(find.text('已归档页面'), findsOneWidget);

      await tester.tap(find.text('已归档页面'));
      await tester.pumpAndSettle();

      expect(repo.listArchivedCalls, 1);
      expect(find.text('旧项目总结'), findsOneWidget);
      expect(find.text('被拒噪音'), findsNothing);

      // 点击已归档条目可打开对应详情 tab
      await tester.tap(find.text('旧项目总结'));
      await tester.pumpAndSettle();
      expect(container.read(selectedWikiSlugProvider), 'topic/old-notes');
      expect(container.read(wikiActiveTabIdProvider), 'page-topic/old-notes');

      // 点击恢复按钮可直接取消归档并回到主列表
      await tester.tap(find.byTooltip('取消归档'));
      await tester.pumpAndSettle();
      expect(repo.unarchiveCalls, 1);
      expect(find.text('暂无已归档页面'), findsOneWidget);
      expect(find.text('旧项目总结'), findsOneWidget);
    },
  );
}
