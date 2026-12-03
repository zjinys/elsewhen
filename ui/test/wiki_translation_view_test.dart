import 'dart:async';

import 'package:elsewhen_ui/l10n/app_localizations.dart';
import 'package:elsewhen_ui/providers/text_translation_provider.dart';
import 'package:elsewhen_ui/widgets/markdown_view.dart';
import 'package:elsewhen_ui/widgets/wiki_translation_view.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/localizations.dart';

Widget host(
  TranslateText translate, {
  String text = '# Original',
  bool editing = false,
  bool inlineToolbar = false,
}) => ProviderScope(
  overrides: [textTranslationProvider.overrideWithValue(translate)],
  child: MaterialApp(
    locale: const Locale('zh'),
    supportedLocales: AppLocalizations.supportedLocales,
    localizationsDelegates: appTestLocalizationDelegates,
    home: Scaffold(
      body: WikiTranslationView(
        markdown: text,
        editing: editing,
        layoutBuilder: inlineToolbar
            ? (toolbar, content) => Column(
                children: [
                  Row(children: [const Text('内容'), const Spacer(), toolbar]),
                  Expanded(child: content),
                ],
              )
            : null,
        child: const Text('Source editor'),
      ),
    ),
  ),
);

void main() {
  testWidgets(
    'inline translation menu shares header and retries on narrow screens',
    (tester) async {
      await tester.binding.setSurfaceSize(const Size(320, 700));
      addTearDown(() => tester.binding.setSurfaceSize(null));
      var calls = 0;
      await tester.pumpWidget(
        host(({required text, required targetLocale}) async {
          expect(targetLocale, 'en');
          if (++calls == 1) throw StateError('offline');
          return 'Translated';
        }, inlineToolbar: true),
      );
      await tester.pumpAndSettle();
      expect(find.byType(DropdownButton<String>), findsNothing);
      final menu = find.byType(PopupMenuButton<String>);
      expect(tester.getCenter(menu).dy, tester.getCenter(find.text('内容')).dy);
      await tester.tap(menu);
      await tester.pumpAndSettle();
      await tester.tap(find.text('译为英语'));
      await tester.pumpAndSettle();
      await tester.tap(menu);
      await tester.pumpAndSettle();
      await tester.tap(find.text('重试'));
      await tester.pumpAndSettle();
      expect(calls, 2);
      expect(find.byType(MarkdownView), findsNWidgets(2));
      expect(tester.takeException(), isNull);
    },
  );
  testWidgets(
    'on-demand bilingual markdown and cached toggle on wide and narrow screens',
    (tester) async {
      var calls = 0;
      final pending = Completer<String>();
      await tester.pumpWidget(
        host(({required text, required targetLocale}) {
          calls++;
          expect(text, '# Original');
          expect(targetLocale, 'zh-Hans');
          return pending.future;
        }),
      );
      await tester.pumpAndSettle();
      expect(calls, 0);
      await tester.tap(find.text('双语对照'));
      await tester.pump();
      expect(find.text('翻译中…'), findsOneWidget);
      pending.complete('# 译文');
      await tester.pumpAndSettle();
      expect(find.byType(MarkdownView), findsNWidgets(2));
      expect(find.byType(SelectionArea), findsWidgets);
      final original = find.byType(MarkdownView).first;
      final translated = find.byType(MarkdownView).last;
      expect(
        tester.getTopLeft(translated).dx,
        greaterThan(tester.getTopLeft(original).dx),
      );
      await tester.binding.setSurfaceSize(const Size(380, 800));
      await tester.pumpAndSettle();
      expect(
        tester.getTopLeft(translated).dy,
        greaterThan(tester.getTopLeft(original).dy),
      );
      expect(tester.takeException(), isNull);
      await tester.tap(find.text('查看原文'));
      await tester.pumpAndSettle();
      expect(find.text('Source editor'), findsOneWidget);
      await tester.tap(find.text('双语对照'));
      await tester.pumpAndSettle();
      expect(calls, 1);
      await tester.binding.setSurfaceSize(null);
    },
  );

  testWidgets('long source is sent in full to the chunking backend', (
    tester,
  ) async {
    final source = '中' * 11000;
    await tester.pumpWidget(
      host(({required text, required targetLocale}) async {
        expect(text, source);
        return '完整译文';
      }, text: source),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('双语对照'));
    await tester.pumpAndSettle();
    expect(find.byType(MarkdownView), findsNWidgets(2));
  });

  testWidgets('failure preserves editor and retry succeeds', (tester) async {
    var calls = 0;
    await tester.pumpWidget(
      host(({required text, required targetLocale}) async {
        if (++calls == 1) throw StateError('offline');
        return '译文';
      }),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('双语对照'));
    await tester.pumpAndSettle();
    expect(find.text('Source editor'), findsOneWidget);
    await tester.tap(find.text('重试'));
    await tester.pumpAndSettle();
    expect(find.byType(MarkdownView), findsNWidgets(2));
  });

  testWidgets(
    'source changes and language switches invalidate in-flight results',
    (tester) async {
      final requests = <Completer<String>>[];
      final targets = <String>[];
      Future<String> translate({
        required String text,
        required String targetLocale,
      }) {
        targets.add(targetLocale);
        final request = Completer<String>();
        requests.add(request);
        return request.future;
      }

      await tester.pumpWidget(host(translate));
      await tester.pumpAndSettle();
      await tester.tap(find.text('双语对照'));
      await tester.pump();
      await tester.pumpWidget(host(translate, text: 'Updated'));
      requests.first.complete('Stale');
      await tester.pumpAndSettle();
      expect(find.byType(MarkdownView), findsNothing);
      await tester.tap(find.text('双语对照'));
      await tester.pump();
      await tester.tap(find.byType(DropdownButton<String>));
      await tester.pump(const Duration(milliseconds: 300));
      await tester.tap(find.text('译为英语').last);
      await tester.pump();
      requests[1].complete('旧译文');
      await tester.pumpAndSettle();
      expect(find.byType(MarkdownView), findsNothing);
      await tester.tap(find.text('双语对照'));
      await tester.pump();
      requests.last.complete('English');
      await tester.pumpAndSettle();
      expect(targets, ['zh-Hans', 'zh-Hans', 'en']);
      expect(find.byType(MarkdownView), findsNWidgets(2));
    },
  );

  testWidgets(
    'editing hides translation actions and disposal ignores response',
    (tester) async {
      final pending = Completer<String>();
      Future<String> translate({
        required String text,
        required String targetLocale,
      }) => pending.future;
      await tester.pumpWidget(host(translate, editing: true));
      await tester.pumpAndSettle();
      expect(find.text('双语对照'), findsNothing);
      await tester.pumpWidget(host(translate));
      await tester.pumpAndSettle();
      await tester.tap(find.text('双语对照'));
      await tester.pump();
      await tester.pumpWidget(const SizedBox());
      pending.complete('Late');
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
    },
  );
}
