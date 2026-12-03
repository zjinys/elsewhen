import 'dart:convert';

import 'package:elsewhen_ui/bridge/rust_bridge_repository.dart';
import 'package:elsewhen_ui/screens/personal_memory_screen.dart';
import 'package:elsewhen_ui/l10n/app_localizations.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/localizations.dart';

class MemoryFake extends RustBridgeRepository {
  String text = '你偏好简洁直接的交流。';
  String revision = 'first';
  String? editedRevision;
  String? forgottenText;
  @override
  Future<String> getPersonalMemory() async => jsonEncode({
    'revision': revision,
    'updated_at': '',
    'text': text,
    'forgotten': forgottenText == null
        ? []
        : [
            {'id': 'paragraph', 'text': forgottenText},
          ],
    'paragraphs': text.isEmpty
        ? []
        : [
            {'id': 'paragraph', 'text': text, 'manual': true, 'sources': []},
          ],
  });
  @override
  Future<void> editPersonalMemory(
    String expectedRevision,
    String content,
  ) async {
    editedRevision = expectedRevision;
    text = content;
    revision = 'next';
  }

  @override
  Future<void> forgetPersonalMemory(
    String expectedRevision,
    String paragraphId,
  ) async {
    editedRevision = expectedRevision;
    forgottenText = text;
    text = '';
    revision = 'forgotten';
  }

  @override
  Future<void> restorePersonalMemory(
    String expectedRevision,
    String paragraphId,
  ) async {
    editedRevision = expectedRevision;
    text = forgottenText!;
    forgottenText = null;
    revision = 'restored';
  }
}

void main() {
  Future<void> mount(WidgetTester tester, MemoryFake repo) async {
    await tester.pumpWidget(
      ProviderScope(
        overrides: [storageRepositoryProvider.overrideWithValue(repo)],
        child: MaterialApp(
          locale: const Locale('zh'),
          localizationsDelegates: appTestLocalizationDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: const PersonalMemoryScreen(),
        ),
      ),
    );
    await tester.pumpAndSettle();
  }

  testWidgets('shows coherent prose and forgets without an approval card', (
    tester,
  ) async {
    final repo = MemoryFake();
    await mount(tester, repo);
    expect(find.text(repo.text), findsOneWidget);
    expect(find.text('待确认'), findsNothing);
    await tester.tap(find.text('忘记这段'));
    await tester.pumpAndSettle();
    expect(repo.editedRevision, 'first');
    expect(repo.text, isEmpty);
    expect(find.byType(AlertDialog), findsNothing);
    await tester.tap(find.text('已忘记的内容'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('恢复使用'));
    await tester.pumpAndSettle();
    expect(repo.editedRevision, 'forgotten');
    expect(find.text(repo.text), findsOneWidget);
    expect(repo.forgottenText, isNull);
    await tester.pumpWidget(const SizedBox());
  });
  testWidgets('edits the displayed revision directly', (tester) async {
    final repo = MemoryFake();
    await mount(tester, repo);
    await tester.tap(find.text('编辑'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField), '我偏好完整解释。');
    await tester.tap(find.text('保存'));
    await tester.pumpAndSettle();
    expect(repo.editedRevision, 'first');
    expect(find.text('我偏好完整解释。'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('renders paragraph metadata pills and expandable sources', (
    tester,
  ) async {
    final repo = _RichMemoryFake();
    await mount(tester, repo);
    expect(find.text('第一段自动整理的记忆。'), findsOneWidget);
    expect(find.text('第二段人工编辑的记忆。'), findsOneWidget);
    expect(find.text('你编辑的内容'), findsOneWidget);
    expect(find.text('2'), findsOneWidget);

    await tester.ensureVisible(find.text('来源与更新'));
    await tester.tap(find.text('来源与更新'));
    await tester.pumpAndSettle();
    expect(find.text('原文引用一'), findsOneWidget);
    expect(find.text('msg-1'), findsOneWidget);
    expect(tester.takeException(), isNull);
    await tester.pumpWidget(const SizedBox());
  });
}

class _RichMemoryFake extends MemoryFake {
  @override
  Future<String> getPersonalMemory() async => jsonEncode({
    'revision': 'rev-2',
    'updated_at': '2026-12-03T03:00:00Z',
    'text': '第一段自动整理的记忆。\n\n第二段人工编辑的记忆。',
    'forgotten': [],
    'paragraphs': [
      {
        'id': 'p1',
        'text': '第一段自动整理的记忆。',
        'manual': false,
        'lifetime': {'kind': 'temporary', 'expires_at': '2026-12-10T03:00:00Z'},
        'sources': [
          {'id': 'msg-1', 'version': 'v1', 'quote': '原文引用一'},
          {'id': 'msg-2', 'version': 'v1', 'quote': '原文引用二'},
        ],
      },
      {
        'id': 'p2',
        'text': '第二段人工编辑的记忆。',
        'manual': true,
        'lifetime': {'kind': 'stable'},
        'sources': [],
      },
    ],
  });
}
