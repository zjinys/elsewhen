import 'package:elsewhen_ui/bridge/api.dart' as api;
import 'package:elsewhen_ui/bridge/rust_bridge_repository.dart';
import 'package:elsewhen_ui/l10n/app_localizations.dart';
import 'package:elsewhen_ui/models/goal.dart';
import 'package:elsewhen_ui/widgets/goal_workspace_panel.dart';
import 'package:elsewhen_ui/widgets/markdown_view.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_goal_repo.dart';
import 'support/localizations.dart';

void main() {
  for (final width in [1200.0, 390.0]) {
    testWidgets('long document reader stays closable at width $width', (
      tester,
    ) async {
      tester.view.physicalSize = Size(width, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final repo = FakeGoalChatRepo();
      final content =
          '# 文档正文\n\n${List.generate(80, (i) => '第 $i 段：保留完整交付内容。').join('\n\n')}\n\n文末标记';
      final workspace = await repo.saveGoalDeliverable(
        goalId: 'g1',
        title: '交付文档',
        content: content,
        sourceMessageId: 'source-message',
      );
      final documentId = workspace.deliverables.single.id;
      String? copied;
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async {
          if (call.method == 'Clipboard.setData') {
            copied = (call.arguments as Map)['text'] as String;
          }
          return null;
        },
      );
      addTearDown(
        () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          null,
        ),
      );
      final goal = Goal.fromDto(
        const api.GoalDto(
          id: 'g1',
          content: '上线',
          phase: 'near',
          status: 'active',
          createdAt: '2026-12-03T00:00:00Z',
          updatedAt: '2026-12-03T00:00:00Z',
        ),
      );
      await tester.pumpWidget(
        ProviderScope(
          overrides: [storageRepositoryProvider.overrideWithValue(repo)],
          child: MaterialApp(
            locale: const Locale('zh'),
            supportedLocales: AppLocalizations.supportedLocales,
            localizationsDelegates: appTestLocalizationDelegates,
            home: Scaffold(
              body: SingleChildScrollView(
                child: GoalExecutionWorkspace(goal: goal),
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      final tile = find.byKey(ValueKey('goal-document-$documentId'));
      final tileHeight = tester.getSize(tile).height;
      expect(tileHeight, lessThan(150));
      expect(find.byType(MarkdownView), findsNothing);
      await tester.tap(find.text('交付文档'));
      await tester.pumpAndSettle();
      final reader = find.byKey(const ValueKey('goal-document-reader'));
      expect(reader, findsOneWidget);
      final markdown = find.descendant(
        of: reader,
        matching: find.byType(MarkdownView),
      );
      expect(tester.widget<MarkdownView>(markdown).markdown, content);
      final close = find.descendant(of: reader, matching: find.byTooltip('关闭'));
      final closePosition = tester.getCenter(close);
      final scrollable = find.descendant(
        of: reader,
        matching: find.byType(Scrollable),
      );
      tester
          .state<ScrollableState>(scrollable.first)
          .position
          .jumpTo(
            tester
                .state<ScrollableState>(scrollable.first)
                .position
                .maxScrollExtent,
          );
      await tester.pumpAndSettle();
      expect(tester.getCenter(close), closePosition);
      expect(close.hitTestable(), findsOneWidget);
      await tester.tap(
        find.descendant(of: reader, matching: find.byTooltip('复制')),
      );
      await tester.pumpAndSettle();
      expect(copied, content);
      await tester.tap(close);
      await tester.pumpAndSettle();
      expect(reader, findsNothing);
      expect(tester.getSize(tile).height, tileHeight);
      expect(find.byType(MarkdownView), findsNothing);

      // 再打开后 Esc 返回列表，无需滚回文档顶部。
      await tester.tap(tile);
      await tester.pumpAndSettle();
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(reader, findsNothing);

      // 阅读弹窗可转入已有编辑流程，关闭后列表显示新内容。
      await tester.tap(tile);
      await tester.pumpAndSettle();
      await tester.tap(
        find.descendant(of: reader, matching: find.byTooltip('编辑')),
      );
      await tester.pumpAndSettle();
      expect(reader, findsNothing);
      await tester.enterText(find.widgetWithText(TextField, '正文'), '修订后的正文');
      await tester.tap(find.widgetWithText(FilledButton, '保存'));
      await tester.pumpAndSettle();
      expect(find.text('修订后的正文'), findsOneWidget);
      expect(
        (await repo.getGoalWorkspace('g1')).deliverables.single.sourceMessageId,
        'source-message',
      );
      await tester.tap(
        find.descendant(of: tile, matching: find.byTooltip('删除')),
      );
      await tester.pumpAndSettle();
      expect(tile, findsNothing);
      expect(tester.takeException(), isNull);
    });
  }
}
