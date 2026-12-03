import 'package:elsewhen_ui/bridge/api.dart' as api;
import 'package:elsewhen_ui/l10n/app_localizations.dart';
import 'package:elsewhen_ui/widgets/provider_capabilities_dialog.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/isolated_bridge.dart';

void main() {
  late RustBridgeRepository repository;
  setUpAll(() async {
    repository = await createIsolatedBridge();
  });

  testWidgets(
    'capability editor preserves invalid input then saves verified limits',
    (tester) async {
      final id = (await tester.runAsync(
        () => repository.saveAiProviderConfig(
          const api.AiProviderConfigDto(
            id: '',
            name: 'capability editor',
            providerType: 'openai-compatible',
            baseUrl: 'http://127.0.0.1:1',
            model: 'fixture',
            apiKeySource: '',
            apiKey: 'fixture',
            hasApiKey: true,
            isActive: false,
            temperature: 0.1,
          ),
        ),
      ))!;
      final provider = (await tester.runAsync(
        repository.listAiProviderConfigs,
      ))!.firstWhere((value) => value.id == id);
      await tester.pumpWidget(
        MaterialApp(
          locale: const Locale('en'),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: Builder(
            builder: (context) => Scaffold(
              body: TextButton(
                onPressed: () => showDialog<bool>(
                  context: context,
                  builder: (_) =>
                      ProviderCapabilitiesDialog(provider: provider),
                ),
                child: const Text('Open'),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('Open'));
      await tester.pump();
      for (var attempt = 0; attempt < 20; attempt++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 100)),
        );
        await tester.pump();
        if (find.byType(LinearProgressIndicator).evaluate().isEmpty) break;
      }
      await tester.pumpAndSettle();
      final fields = find.byType(TextField);
      expect(fields, findsNWidgets(5));
      await tester.enterText(fields.at(0), '65536');
      await tester.enterText(fields.at(1), '-1');
      await tester.tap(find.text('Save verified capabilities'));
      await tester.pumpAndSettle();
      expect(find.textContaining('positive integers'), findsOneWidget);
      expect(tester.widget<TextField>(fields.at(0)).controller!.text, '65536');
      await tester.enterText(fields.at(1), '8192');
      await tester.enterText(fields.at(2), '2048');
      await tester.enterText(
        fields.at(3),
        'isolated-fixture:model-documentation',
      );
      await tester.tap(find.text('Save verified capabilities'));
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 300)),
      );
      await tester.pumpAndSettle();
      expect(find.byType(ProviderCapabilitiesDialog), findsNothing);
      final saved = await tester.runAsync(
        () => api.getProviderCapabilities(providerId: id),
      );
      expect(saved?.inputLimit, 8192);
      expect(saved?.reasoningInOutput, isNull);
      await tester.runAsync(() => repository.deleteAiProviderConfig(id));
      expect(tester.takeException(), isNull);
    },
  );
}
