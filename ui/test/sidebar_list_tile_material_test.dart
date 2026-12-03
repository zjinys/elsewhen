import 'package:elsewhen_ui/models/conversation.dart';
import 'package:elsewhen_ui/models/wiki_page.dart';
import 'package:elsewhen_ui/providers/conversation_provider.dart';
import 'package:elsewhen_ui/providers/state_holder.dart';
import 'package:elsewhen_ui/providers/wiki_provider.dart';
import 'package:elsewhen_ui/widgets/left_sidebar.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// 回归：导航抽屉里的 ListTile 有最近的 Material 兜底，中间没有带底色的
/// DecoratedBox。
///
/// ListTile 的 selectedTileColor / ink 画在最近的 Material 上；若中间的
/// DecoratedBox 先铺了底色，ListTile 会触发
/// "ListTile background color or ink splashes may be invisible"。
void main() {
  testWidgets('对话最近页面面板的 ListTile 不触发背景不可见断言', (tester) async {
    tester.view.physicalSize = const Size(500, 600);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);

    final now = DateTime(2026, 11, 28, 10, 0);
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          sidebarTabProvider.overrideWith(
            () => StateHolder(SidebarTab.conversation),
          ),
          mainConversationProvider.overrideWith(
            (ref) async => Conversation(
              id: 'conv-main',
              title: '主对话流',
              createdAt: now,
              updatedAt: now,
              messageCount: 1,
            ),
          ),
          wikiPagesProvider.overrideWith(
            (ref) async => [
              WikiPageMeta(
                id: 'p1',
                slug: 'topic/test-page',
                kind: 'topic',
                title: '最近知识页',
                summary: '摘要',
                tags: const [],
                evidenceCount: 1,
                firstSeenAt: now,
                lastSeenAt: now,
                status: 'active',
                createdAt: now,
                updatedAt: now,
                area: 'knowledge',
              ),
            ],
          ),
        ],
        child: const MaterialApp(
          home: Scaffold(
            body: SizedBox(width: 280, height: 600, child: LeftSidebar()),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
    expect(find.byType(ListTile), findsWidgets);
    expect(find.text('最近知识页'), findsOneWidget);
  });
}
