import 'dart:convert';

import 'package:elsewhen_ui/bridge/rust_bridge_repository.dart';
import 'package:elsewhen_ui/l10n/localization.dart';
import 'package:elsewhen_ui/widgets/markdown_view.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/localizations.dart';

class _HistoryRepository extends RustBridgeRepository {
  final calls = <(String, String, String, String, int)>[];
  bool unavailable = false;
  @override
  Future<String> readEpisodicHistory(
    String target,
    String conversation,
    String message,
    String version,
    int start,
  ) async {
    calls.add((target, conversation, message, version, start));
    if (unavailable) throw StateError('changed');
    return jsonEncode({
      'current_state': {'conversation_title': '方案讨论'},
      'messages': [
        {
          'message_id': message,
          'role': 'user',
          'recorded_at': '2026-11-20',
          'excerpt': start == 0 ? '用户原话：预算有限' : '用户原话的后续条件',
          'next_start_char': start == 0 ? 100 : null,
        },
      ],
    });
  }
}

void main() {
  for (final locale in [const Locale('zh'), const Locale('en')]) {
    testWidgets(
      'history citation reads checked originals and continues in ${locale.languageCode}',
      (tester) async {
        final repo = _HistoryRepository();
        await tester.pumpWidget(
          ProviderScope(
            overrides: [storageRepositoryProvider.overrideWithValue(repo)],
            child: MaterialApp(
              localizationsDelegates: appTestLocalizationDelegates,
              supportedLocales: AppLocalizations.supportedLocales,
              locale: locale,
              home: const Scaffold(
                body: SelectionArea(
                  child: MarkdownView(
                    markdown: '[查看原文](history:source/input?version=v1)',
                    historyTargetConversationId: 'target',
                  ),
                ),
              ),
            ),
          ),
        );
        await tester.tap(find.text('查看原文', findRichText: true));
        await tester.pumpAndSettle();
        expect(repo.calls, [('target', 'source', 'input', 'v1', 0)]);
        expect(find.text('用户原话：预算有限'), findsOneWidget);
        final label = locale.languageCode == 'zh'
            ? '继续读取这条消息'
            : 'Continue reading this message';
        await tester.tap(find.text(label));
        await tester.pumpAndSettle();
        expect(repo.calls.last, ('target', 'source', 'input', 'v1', 100));
        expect(find.text('用户原话的后续条件'), findsOneWidget);
        await tester.tap(
          find.text(locale.languageCode == 'zh' ? '关闭' : 'Close'),
        );
        await tester.pumpAndSettle();
        repo.unavailable = true;
        await tester.tap(find.text('查看原文', findRichText: true));
        await tester.pumpAndSettle();
        expect(
          find.textContaining(
            locale.languageCode == 'zh' ? '来源已变化' : 'The source changed',
          ),
          findsOneWidget,
        );
        expect(find.text('用户原话：预算有限'), findsNothing);
      },
    );
  }
}
