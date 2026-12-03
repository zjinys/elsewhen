import 'dart:convert';

import 'package:elsewhen_ui/bridge/rust_bridge_repository.dart';
import 'package:elsewhen_ui/l10n/localization.dart';
import 'package:elsewhen_ui/widgets/message_memory_usage.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/localizations.dart';

class _UsageRepository extends RustBridgeRepository {
  Map<String, dynamic> data = {'recorded': false};
  final calls = <(String, String)>[];
  @override
  Future<String> getMessageMemoryUsage(
    String conversationId,
    String messageId,
  ) async {
    calls.add((conversationId, messageId));
    return jsonEncode(data);
  }
}

void main() {
  testWidgets(
    'usage reads the selected message once and discloses missing records',
    (tester) async {
      final repo = _UsageRepository();
      await tester.pumpWidget(
        ProviderScope(
          overrides: [storageRepositoryProvider.overrideWithValue(repo)],
          child: MaterialApp(
            localizationsDelegates: appTestLocalizationDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            locale: const Locale('zh'),
            home: const Scaffold(
              body: MessageMemoryUsage(
                conversationId: 'conversation',
                messageId: 'answer',
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.byIcon(Icons.data_usage_outlined));
      await tester.pumpAndSettle();
      expect(repo.calls, [('conversation', 'answer')]);
      expect(find.textContaining('不能据此判断当时没有使用历史或记忆'), findsOneWidget);
      await tester.tap(find.text('关闭'));
      await tester.pumpAndSettle();
      repo.data = {
        'recorded': true,
        'truncated': true,
        'attempts': [
          {
            'model': 'model',
            'attempt': 1,
            'transport': 'unknown',
            'narrative_memory': [
              {
                'revision': 'narrative-revision',
                'paragraph_ids': ['paragraph-id'],
              },
            ],
            'segments': [
              {
                'segment': {
                  'purpose': 'personal_memory',
                  'identity_hash': 'source-hash',
                  'version': 'version-hash',
                },
                'selection': 'omitted',
              },
            ],
          },
        ],
      };
      await tester.tap(find.byIcon(Icons.data_usage_outlined));
      await tester.pumpAndSettle();
      expect(find.textContaining('传输结果不明'), findsOneWidget);
      expect(find.textContaining('已裁剪'), findsOneWidget);
      expect(find.textContaining('source-hash'), findsOneWidget);
      expect(find.textContaining('截断'), findsOneWidget);
      expect(find.textContaining('记忆版本: narrative-revision'), findsOneWidget);
      expect(find.textContaining('使用段落: paragraph-id'), findsOneWidget);
    },
  );
}
