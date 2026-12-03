import 'dart:convert';

import 'package:elsewhen_ui/bridge/rust_bridge_repository.dart';
import 'package:elsewhen_ui/l10n/localization.dart';
import 'package:elsewhen_ui/models/todo.dart';
import 'package:elsewhen_ui/widgets/task_results_dialog.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/localizations.dart';

class _Repository extends RustBridgeRepository {
  bool fail = true;
  final calls = <(String, String, String, String?)>[];
  @override
  Future<String> getTodoResults(String id) async => jsonEncode({'results': []});
  @override
  Future<String> recordTodoResult(
    String id,
    String text,
    String key, {
    String? correctsEventId,
  }) async {
    calls.add((id, text, key, correctsEventId));
    if (fail) throw StateError('fixture failure');
    return 'saved-event';
  }
}

void main() {
  for (final locale in ['zh', 'en']) {
    testWidgets(
      '$locale outcome save failure retains draft and idempotency key on narrow screen',
      (tester) async {
        tester.view.physicalSize = const Size(380, 800);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final repo = _Repository();
        final todo = Todo(
          id: 'todo',
          title: 'Backup',
          status: TodoStatus.open,
          priority: 'normal',
          createdAt: DateTime(2026),
          updatedAt: DateTime(2026),
        );
        final strings = lookupAppLocalizations(Locale(locale));
        await tester.pumpWidget(
          ProviderScope(
            overrides: [storageRepositoryProvider.overrideWithValue(repo)],
            child: MaterialApp(
              locale: Locale(locale),
              localizationsDelegates: appTestLocalizationDelegates,
              supportedLocales: AppLocalizations.supportedLocales,
              home: Scaffold(
                body: Builder(
                  builder: (context) => TextButton(
                    onPressed: () => showTaskResults(context, todo),
                    child: const Text('open'),
                  ),
                ),
              ),
            ),
          ),
        );
        await tester.tap(find.text('open'));
        await tester.pumpAndSettle();
        await tester.enterText(find.byType(TextField), 'Restore passed');
        await tester.tap(find.text(strings.save));
        await tester.pumpAndSettle();
        expect(
          find.widgetWithText(TextField, 'Restore passed'),
          findsOneWidget,
        );
        expect(repo.calls.length, 1);
        repo.fail = false;
        await tester.tap(find.text(strings.save));
        await tester.pumpAndSettle();
        expect(repo.calls.length, 2);
        expect(repo.calls[0], repo.calls[1]);
        expect(find.widgetWithText(TextField, 'Restore passed'), findsNothing);
        expect(tester.takeException(), isNull);
      },
    );
  }
}
