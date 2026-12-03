import 'dart:async';

import 'package:elsewhen_ui/l10n/app_localizations.dart';
import 'package:elsewhen_ui/providers/text_translation_provider.dart';
import 'package:elsewhen_ui/widgets/translatable_text.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/localizations.dart';

Widget host(
  TranslateText translate,
  Widget child, {
  Locale locale = const Locale('zh'),
}) => ProviderScope(
  overrides: [textTranslationProvider.overrideWithValue(translate)],
  child: MaterialApp(
    locale: locale,
    supportedLocales: AppLocalizations.supportedLocales,
    localizationsDelegates: appTestLocalizationDelegates,
    home: Scaffold(body: child),
  ),
);

void main() {
  testWidgets(
    'translates on demand, disables duplicate requests and reuses result',
    (tester) async {
      final pending = Completer<String>();
      var calls = 0;
      await tester.pumpWidget(
        host(({required text, required targetLocale}) {
          expect(text, 'Translate where you type');
          expect(targetLocale, 'zh');
          calls++;
          return pending.future;
        }, const TranslatableText('Translate where you type')),
      );
      await tester.pumpAndSettle();
      expect(calls, 0);
      await tester.tap(find.text('翻译'));
      await tester.pump();
      expect(find.text('翻译中…'), findsOneWidget);
      expect(
        tester.widget<TextButton>(find.byType(TextButton)).onPressed,
        isNull,
      );
      pending.complete('在输入位置翻译');
      await tester.pumpAndSettle();
      expect(find.text('在输入位置翻译'), findsOneWidget);
      expect(find.text('AI 译文'), findsOneWidget);
      await tester.tap(find.text('查看原文'));
      await tester.pumpAndSettle();
      expect(find.text('Translate where you type'), findsOneWidget);
      await tester.tap(find.text('查看译文'));
      await tester.pumpAndSettle();
      expect(find.text('在输入位置翻译'), findsOneWidget);
      expect(calls, 1);
    },
  );

  testWidgets('failure preserves original and permits retry', (tester) async {
    var calls = 0;
    await tester.pumpWidget(
      host(({required text, required targetLocale}) async {
        if (++calls == 1) throw StateError('offline');
        return '译文';
      }, const TranslatableText('Original')),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('翻译'));
    await tester.pumpAndSettle();
    expect(find.text('Original'), findsOneWidget);
    await tester.tap(find.text('重试'));
    await tester.pumpAndSettle();
    expect(find.text('译文'), findsOneWidget);
    expect(calls, 2);
  });

  testWidgets('changing text or target language discards stale responses', (
    tester,
  ) async {
    final requests = <Completer<String>>[];
    final targets = <String>[];
    Future<String> translate({
      required String text,
      required String targetLocale,
    }) {
      targets.add(targetLocale);
      final pending = Completer<String>();
      requests.add(pending);
      return pending.future;
    }

    await tester.pumpWidget(host(translate, const TranslatableText('First')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('翻译'));
    await tester.pump();
    await tester.pumpWidget(
      host(translate, const TranslatableText('Second', targetLocale: 'ja')),
    );
    requests.first.complete('旧译文');
    await tester.pumpAndSettle();
    expect(find.text('旧译文'), findsNothing);
    expect(find.text('Second'), findsOneWidget);
    await tester.tap(find.text('翻译'));
    await tester.pump();
    requests.last.complete('新しい訳');
    await tester.pumpAndSettle();
    expect(find.text('新しい訳'), findsOneWidget);
    expect(targets, ['zh', 'ja']);
    await tester.pumpWidget(
      host(translate, const TranslatableText('Second', targetLocale: 'en')),
    );
    await tester.pumpAndSettle();
    expect(find.text('Second'), findsOneWidget);
    expect(find.text('新しい訳'), findsNothing);
  });

  testWidgets('closing a translating widget ignores its completion', (
    tester,
  ) async {
    final pending = Completer<String>();
    await tester.pumpWidget(
      host(
        ({required text, required targetLocale}) => pending.future,
        const TranslatableText('Original'),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('翻译'));
    await tester.pump();
    await tester.pumpWidget(const SizedBox());
    pending.complete('译文');
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
  });
}
