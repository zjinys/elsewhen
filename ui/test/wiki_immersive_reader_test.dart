import 'package:appflowy_editor/appflowy_editor.dart';
import 'package:elsewhen_ui/bridge/rust_bridge_repository.dart';
import 'package:elsewhen_ui/l10n/app_localizations.dart';
import 'package:elsewhen_ui/models/relation.dart';
import 'package:elsewhen_ui/models/settings.dart';
import 'package:elsewhen_ui/models/wiki_page.dart';
import 'package:elsewhen_ui/providers/wiki_provider.dart';
import 'package:elsewhen_ui/theme/app_theme.dart';
import 'package:elsewhen_ui/widgets/wiki_page_detail_view.dart';
import 'package:elsewhen_ui/wiki/wiki_content_editor.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/localizations.dart';

void main() {
  const slug = 'habit/evening-walk';

  final longMarkdown = [
    '# 第一章 建立节奏',
    for (var i = 1; i <= 18; i++)
      '- 2026-10-${i.toString().padLeft(2, '0')} 晚饭后去小公园散步并记录当天状态与感受（条目 $i）。',
    '## 第二章 长期观察结论',
    for (var i = 1; i <= 18; i++)
      '第 $i 段深入复盘说明为什么低门槛动作更容易跨过启动阻力并在四周内自然固化为习惯。',
  ].join('\n\n');

  Future<void> pumpWikiPage(
    WidgetTester tester, {
    required String contentMd,
    String title = '晚饭后散步习惯',
    AppThemeVariant variant = AppThemeVariant.softDark,
  }) async {
    tester.view.physicalSize = const Size(1280, 760);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);

    final container = ProviderContainer(
      overrides: [
        storageRepositoryProvider.overrideWithValue(
          _ImmersiveFakeWikiRepo(title: title, contentMd: contentMd),
        ),
      ],
    );
    addTearDown(container.dispose);
    container.read(wikiOpenTabsProvider.notifier).set([
      const ImportTabEntry(),
      PageTabEntry(slug: slug, title: title),
    ]);
    container.read(wikiActiveTabIdProvider.notifier).set('page-$slug');

    final brightness = variant == AppThemeVariant.light
        ? Brightness.light
        : Brightness.dark;
    AppTheme.apply(brightness, variant: variant);
    addTearDown(() => AppTheme.apply(Brightness.dark, variant: AppThemeVariant.dark));
    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp(
          locale: const Locale('zh'),
          supportedLocales: AppLocalizations.supportedLocales,
          localizationsDelegates: [
            ...appTestLocalizationDelegates,
            AppFlowyEditorLocalizations.delegate,
          ],
          theme: AppTheme.buildTheme(
            AppThemePreset.amber,
            brightness,
            variant: variant,
          ),
          home: const Scaffold(body: WikiPageDetailView()),
        ),
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));
  }

  testWidgets('沉浸阅读展示顶部 HUD、文头阅读信息、柔亮文字色与干净收口翻译菜单', (
    tester,
  ) async {
    await pumpWikiPage(
      tester,
      contentMd: '# 引言\n\n这是一段用于测试短文章阅读与字色校準的正文。',
      variant: AppThemeVariant.softDark,
    );

    await tester.tap(find.byIcon(Icons.menu_book_outlined));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));

    // HUD 核心控件：关闭、目录开关、进度百分比、翻译菜单（无内联 DropdownButton）、AA 设置
    expect(find.byTooltip('退出沉浸阅读（Esc）'), findsOneWidget);
    expect(find.byTooltip('目录'), findsOneWidget);
    expect(find.byTooltip('正文阅读设置（字体 / 字号 / 行距）'), findsNWidgets(2));
    expect(find.byIcon(Icons.translate), findsWidgets);
    expect(find.byType(DropdownButton<String>), findsNothing);

    // 滚动文头包含类型标签与阅读时长（底层常规视图 + 顶层沉浸覆盖层各一份）
    expect(find.textContaining('不足 1 分钟'), findsNWidgets(2));
    expect(find.text('— 全文完 —'), findsNWidgets(2));

    // 沉浸模式在 softDark 下直接使用 calibrated textPrimary 而非偏暗 textSecondary
    final immersiveEditor = tester.widget<WikiContentEditor>(
      find
          .descendant(
            of: find.byType(Overlay),
            matching: find.byType(WikiContentEditor),
          )
          .last,
    );
    expect(immersiveEditor.relaxedReading, isTrue);
    expect(immersiveEditor.enableScrollController, isTrue);
    expect(
      immersiveEditor.textColor,
      AppThemePalette.softDark.textPrimary,
    );

    // Esc 退出沉浸覆盖层，无 GlobalKey 冲突或异常
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pump();
    expect(find.byTooltip('退出沉浸阅读（Esc）'), findsNothing);
    expect(find.byTooltip('正文阅读设置（字体 / 字号 / 行距）'), findsOneWidget);
    expect(find.textContaining('不足 1 分钟'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('长文沉浸模式支持目录展开跳转、滚动进度与回到顶部', (tester) async {
    await pumpWikiPage(
      tester,
      contentMd: longMarkdown,
      variant: AppThemeVariant.softDark,
    );

    await tester.tap(find.byIcon(Icons.menu_book_outlined));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));

    expect(find.text('回到顶部'), findsNothing);

    // 打开目录大纲并点击「第二章 长期观察结论」
    await tester.tap(find.byTooltip('目录'));
    await tester.pumpAndSettle();
    expect(find.text('第一章 建立节奏'), findsWidgets);
    expect(find.text('第二章 长期观察结论'), findsWidgets);

    final outlineHeading = find
        .descendant(
          of: find.byType(ListView),
          matching: find.text('第二章 长期观察结论'),
        )
        .first;
    await tester.tap(outlineHeading);
    await tester.pumpAndSettle();

    // 滚动离开顶部后应出现「回到顶部」按钮
    expect(find.text('回到顶部'), findsOneWidget);

    await tester.tap(find.text('回到顶部'));
    await tester.pumpAndSettle();
    expect(find.text('回到顶部'), findsNothing);

    await tester.tap(find.byTooltip('退出沉浸阅读（Esc）'));
    await tester.pump();
    expect(find.byTooltip('退出沉浸阅读（Esc）'), findsNothing);
    expect(tester.takeException(), isNull);
  });

  testWidgets('常规知识页浏览态使用舒展纸面卡片与阅读摘要，切入编辑态立即恢复全宽编辑', (
    tester,
  ) async {
    await pumpWikiPage(
      tester,
      contentMd: '# 摘要\n\n- 第一条记录\n- 第二条记录',
      variant: AppThemeVariant.softDark,
    );

    expect(find.textContaining('不足 1 分钟'), findsOneWidget);
    expect(find.text('— 全文完 —'), findsOneWidget);

    final browseEditor = tester.widget<WikiContentEditor>(
      find.byType(WikiContentEditor),
    );
    expect(browseEditor.editable, isFalse);
    expect(browseEditor.relaxedReading, isTrue);
    expect(browseEditor.textColor, AppThemePalette.softDark.textPrimary);

    await tester.tap(find.text('编辑正文'));
    await tester.pump();

    final editEditor = tester.widget<WikiContentEditor>(
      find.byType(WikiContentEditor),
    );
    expect(editEditor.editable, isTrue);
    expect(editEditor.relaxedReading, isFalse);
    expect(editEditor.header, isNull);
    expect(editEditor.footer, isNull);
    expect(tester.takeException(), isNull);
  });
}

class _ImmersiveFakeWikiRepo extends RustBridgeRepository {
  _ImmersiveFakeWikiRepo({required this.title, required this.contentMd});

  final String title;
  final String contentMd;

  @override
  Future<WikiPage?> getWikiPage(String slug) async => WikiPage(
    id: 'p-immersive',
    slug: slug,
    kind: 'habit',
    title: title,
    summary: '',
    contentMd: contentMd,
    tags: const ['健康', '习惯'],
    sourceEventIds: const [],
    evidenceCount: 0,
    firstSeenAt: DateTime(2026),
    lastSeenAt: DateTime(2026),
    status: 'active',
    createdAt: DateTime(2026),
    updatedAt: DateTime(2026),
    area: 'insight',
  );

  @override
  Future<List<Relation>> listRelationsForPage(String slug) async => const [];

  @override
  Future<List<WikiPage>> listWikiPages({String? kind, String? area}) async =>
      const [];
}
