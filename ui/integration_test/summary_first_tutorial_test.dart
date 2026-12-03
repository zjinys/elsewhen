// Opt-in native App acceptance. Only synthetic pages enter the real provider.
// Run with ELSEWHEN_APP_ACCEPTANCE=1, an explicit .env path and report path.
import 'dart:convert';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:elsewhen_ui/bridge/api.dart' as api;
import 'package:elsewhen_ui/l10n/app_localizations.dart';
import 'package:elsewhen_ui/providers/conversation_provider.dart';
import 'package:elsewhen_ui/screens/main_screen.dart';
import 'package:elsewhen_ui/theme/app_theme.dart';
import 'package:elsewhen_ui/models/settings.dart';
import 'package:elsewhen_ui/widgets/composer_field.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter/rendering.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';

import '../test/support/isolated_bridge.dart';
import '../test/support/localizations.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets('native detached tutorial, concurrent chat and title correction', (
    tester,
  ) async {
    final environment = Platform.environment;
    // integration_test deliberately leaves the native keyboard connected.
    // Register the test IME so repeated enterText targets the active client.
    tester.testTextInput.register();
    addTearDown(tester.testTextInput.unregister);
    final fixture = environment['ELSEWHEN_APP_ACCEPTANCE_FIXTURE'] == '1';
    final ruleAcceptance = environment['ELSEWHEN_APP_ACCEPTANCE_RULES'] == '1';
    final requestLimit = ruleAcceptance ? 5 : 28;
    var quality = 'unverified';
    final outboxAcceptance =
        environment['ELSEWHEN_APP_ACCEPTANCE_OUTBOX'] == '1';
    var releaseOutbox = outboxAcceptance;
    final retryAcceptance = environment['ELSEWHEN_APP_ACCEPTANCE_RETRY'] == '1';
    var rejectSummaries = retryAcceptance;
    final contextWindow = int.parse(
      environment['ELSEWHEN_APP_ACCEPTANCE_CONTEXT'] ?? '32768',
    );
    if (environment['ELSEWHEN_APP_ACCEPTANCE'] != '1') {
      fail(
        'Opt-in real-provider App acceptance requires ELSEWHEN_APP_ACCEPTANCE=1',
      );
    }
    final report = File(environment['ELSEWHEN_APP_ACCEPTANCE_REPORT']!);
    final values = <String, String>{};
    for (final line
        in fixture
            ? <String>[]
            : File(environment['ELSEWHEN_APP_ACCEPTANCE_ENV_FILE']!)
                  .readAsLinesSync()) {
      final split = line.indexOf('=');
      if (line.trimLeft().startsWith('#') || split < 1) continue;
      values[line.substring(0, split).trim()] = line
          .substring(split + 1)
          .trim()
          .replaceAll(RegExp(r'''^['"]|['"]$'''), '');
    }
    String config(String key) =>
        environment[key] ??
        values[key] ??
        (fixture ? 'gpt-4o' : throw StateError('Missing $key'));
    final metrics = <Map<String, Object?>>[];
    final stages = <Map<String, Object?>>[];
    final actions = <Map<String, Object?>>[];
    final started = DateTime.now();
    final model = config('ELSEWHEN_AI_MODEL');
    void save() => report.writeAsStringSync(
      const JsonEncoder.withIndent('  ').convert({
        'scope': ruleAcceptance
            ? 'Native Linux MainScreen, synthetic rule check, real input, background worker and open conversation.'
            : 'Native Linux MainScreen, actual input and Rust bridge/chat runs, isolated synthetic pages. Does not prove production/original-conversation acceptance.',
        'provider_kind': fixture ? 'mock, UI behavior only' : 'real provider',
        'model': model,
        'context_window': contextWindow,
        'relay_max_output_tokens': 'unchanged from Rust request',
        'retry_acceptance': retryAcceptance,
        'rust_output_reserve': 'see each task provider_attempts Budget receipt',
        'max_physical_requests': requestLimit,
        'elapsed_ms': DateTime.now().difference(started).inMilliseconds,
        'requests': metrics,
        'stages': stages,
        'ui_actions': actions,
        'quality_status': quality,
      }),
    );
    final upstream = HttpClient()
      ..connectionTimeout = const Duration(seconds: 90);
    final relay = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    addTearDown(() async {
      upstream.close(force: true);
      await relay.close(force: true);
      save();
    });
    relay.listen((incoming) async {
      if (incoming.uri.path != '/v1/chat/completions' ||
          metrics.length >= requestLimit) {
        incoming.response.statusCode = HttpStatus.tooManyRequests;
        await incoming.response.close();
        return;
      }
      final metric = <String, Object?>{
        'index': metrics.length + 1,
        'state': 'started',
      };
      metrics.add(metric);
      save();
      try {
        final payload = jsonDecode(
          await utf8.decoder.bind(incoming).join(),
        ) as Map<String, dynamic>;
        final messageText = jsonEncode(payload['messages']);
        metric['phase'] =
            messageText.contains('"actual_read_receipts"') &&
                !messageText.contains('<knowledge_answer_check>')
            ? 'background_draft'
            : messageText.contains('<knowledge_answer_check>')
            ? 'answer_review'
            : messageText.contains('<page_summary_input>')
            ? 'page_summary'
            : 'answer';
        metric['max_output_tokens'] = payload['max_tokens'];
        metric['contract_errors'] = RegExp(r'knowledge_answer_[a-z_]+')
            .allMatches(messageText)
            .map((match) => match.group(0))
            .toSet()
            .toList();
        if (rejectSummaries && metric['phase'] == 'page_summary') {
          metric['state'] = 'injected_retry_setup_failure';
          incoming.response.statusCode = HttpStatus.serviceUnavailable;
          incoming.response.write(
            '{"error":{"message":"acceptance retry setup"}}',
          );
          return;
        }
        if (fixture) {
          if (metrics.where((m) => m['phase'] == 'page_summary').length == 1 &&
              messageText.contains('<page_summary_input>')) {
            await Future<void>.delayed(const Duration(seconds: 5));
          }
          final reply = _fixtureReply(payload);
          metric['synthetic_output'] = reply;
          metric['state'] = 'mock_completed';
          incoming.response.headers.contentType = ContentType.json;
          incoming.response.write(
            jsonEncode({
              'model': 'gpt-4o',
              'choices': [
                {
                  'message': {'role': 'assistant', 'content': reply},
                  'finish_reason': 'stop',
                },
              ],
            }),
          );
          return;
        }
        final request = await upstream.postUrl(
          Uri.parse(
            '${config('ELSEWHEN_AI_BASE_URL').replaceFirst(RegExp(r'/$'), '')}/chat/completions',
          ),
        );
        request.headers.contentType = ContentType.json;
        request.headers.set(
          HttpHeaders.authorizationHeader,
          'Bearer ${config('ELSEWHEN_AI_API_KEY')}',
        );
        request.write(jsonEncode(payload));
        final response = await request.close().timeout(
          const Duration(seconds: 90),
        );
        incoming.response.statusCode = response.statusCode;
        incoming.response.headers.set(
          HttpHeaders.contentTypeHeader,
          response.headers.contentType.toString(),
        );
        final bytes = <int>[];
        await for (final chunk in response.timeout(
          const Duration(seconds: 90),
        )) {
          if (bytes.length < 1024 * 1024) bytes.addAll(chunk);
          incoming.response.add(chunk);
          await incoming.response.flush();
        }
        final body = utf8.decode(bytes, allowMalformed: true);
        final records =
            response.headers.contentType?.mimeType == 'text/event-stream'
            ? body
                  .split('\n')
                  .where(
                    (line) =>
                        line.startsWith('data:') &&
                        line.substring(5).trim() != '[DONE]',
                  )
                  .map((line) => line.substring(5).trim())
            : [body];
        final output = StringBuffer();
        for (final record in records) {
          try {
            final value = jsonDecode(record) as Map<String, dynamic>;
            if (value['usage'] is Map) metric['usage'] = value['usage'];
            for (final choice in value['choices'] as List? ?? const []) {
              final text = (choice['delta'] ?? choice['message'])?['content'];
              if (text is String && output.length < 65536) output.write(text);
            }
          } on FormatException {
            /* A provider may emit a non-JSON event. */
          }
        }
        metric['synthetic_output'] = output.toString();
        metric['state'] = response.statusCode == 200
            ? 'completed'
            : 'http_${response.statusCode}';
      } catch (_) {
        // Provider errors can contain credentials/URLs. Retain only classification.
        metric['state'] = 'transport_error';
        try {
          incoming.response.statusCode = HttpStatus.badGateway;
        } on StateError {
          // An interrupted streaming reply may already have sent headers.
        }
      } finally {
        await incoming.response.close();
        save();
      }
    });
    final repo = await createIsolatedBridge(runChatQueueWorker: true);
    await api.saveAiProviderConfig(
      provider: api.AiProviderConfigDto(
        id: '',
        name: 'isolated App acceptance',
        providerType: 'openai-compatible',
        baseUrl: 'http://127.0.0.1:${relay.port}/v1',
        model: model,
        apiKeySource: 'inline',
        hasApiKey: true,
        apiKey: 'isolated-relay',
        isActive: true,
        temperature: 0.1,
        maxTokens: 4096,
        contextWindow: contextWindow,
      ),
    );
    if (outboxAcceptance) {
      final injected = await Process.run('sqlite3', [
        '${repo.databasePath}/elsewhen.db',
        "CREATE TRIGGER acceptance_fail_outbox BEFORE INSERT ON messages WHEN NEW.kind='background_result' BEGIN SELECT RAISE(ABORT,'acceptance local delivery failure'); END",
      ]);
      expect(injected.exitCode, 0);
    }
    final sources = <String>[];
    final texts = [
      '步骤：明确并验证受众，围绕一个具体问题选题。适用条件：连续记录7天数据。',
      '作者个案：只在周末发布。限制：不能推断所有账号应在周末发布。',
      '步骤：发布后记录收藏与关注，按相同观察周期复盘。限制：每次复盘必须保存数据。',
      '步骤：先列提纲，检查封面、标题与正文一致。限制：正文必须回答标题的问题。',
      '步骤：发布前检查图片和文字授权。限制：未经授权不得转载他人作品。',
      '另一个作者在工作日发布，与只在周末发布的作者习惯不同。限制：不能推断哪个时段更有效。',
    ];
    for (var index = 0; !ruleAcceptance && index < texts.length; index++) {
      final page = await repo.saveImportedPage(
        title: '小红书账号运营资料第$index篇',
        contentMd: '小红书账号运营规范与教程。${texts[index]}限制：不能保证涨粉，不得刷粉。本页是作者个案。',
        sourceUrl: 'https://example.com/app-source-$index',
        sourceKind: 'webpage',
        tags: [],
      );
      sources.add(page.slug);
    }
    final conversation = await repo.createConversation(title: '主对话流');
    final container = ProviderContainer(
      overrides: [storageRepositoryProvider.overrideWithValue(repo)],
    );
    addTearDown(() async {
      await tester.pumpWidget(const SizedBox.shrink());
      container.dispose();
    });
    container
        .read(selectedConversationIdProvider.notifier)
        .set(conversation.id);
    final screenKey = GlobalKey();
    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp(
          locale: const Locale('zh'),
          supportedLocales: AppLocalizations.supportedLocales,
          localizationsDelegates: appTestLocalizationDelegates,
          theme: AppTheme.buildTheme(
            AppThemePreset.values.first,
            Brightness.light,
          ),
          home: RepaintBoundary(key: screenKey, child: const MainScreen()),
        ),
      ),
    );
    Future<api.ChatRunDto> ask(String text, {bool tutorial = true}) async {
      void action(String name) {
        actions.add({
          'action': name,
          'input': text,
          'elapsed_ms': DateTime.now().difference(started).inMilliseconds,
        });
        save();
      }

      action('loading_previous_run');
      final previous = await api.getLatestChatRun(
        conversationId: conversation.id,
      );
      for (var count = 0; count < 100; count++) {
        if (find.byType(ComposerField).evaluate().isNotEmpty) break;
        await tester.pump(const Duration(milliseconds: 100));
      }
      final composer = find.byType(ComposerField).first;
      action('entering_text');
      await tester.enterText(
        find.descendant(of: composer, matching: find.byType(TextField)),
        text,
      );
      await tester.pump();
      final field = tester.widget<ComposerField>(composer);
      expect(field.controller.text, text);
      expect(
        field.enabled && field.canSend,
        isTrue,
        reason: 'actual App input must be ready before a single send',
      );
      action('tapping_send');
      await tester.tap(
        find.descendant(
          of: composer,
          matching: find.byType(ComposerSendButton),
        ),
      );
      action('awaiting_new_run');
      api.ChatRunDto? run;
      final deadline = DateTime.now().add(const Duration(minutes: 4));
      while (DateTime.now().isBefore(deadline)) {
        await tester.pump(const Duration(milliseconds: 200));
        run = await api.getLatestChatRun(conversationId: conversation.id);
        if (run != null &&
            run.id != previous?.id &&
            !['preparing', 'running', 'cancelling'].contains(run.status)) {
          break;
        }
      }
      expect(run, isNotNull);
      expect(
        run!.id,
        isNot(previous?.id),
        reason: 'the correction must create a distinct run',
      );
      final events = await api.listChatRunEvents(
        conversationId: conversation.id,
        runId: run.id,
        afterSequence: 0,
        limit: 200,
      );
      final ledger = await Process.run('sqlite3', [
        '${repo.databasePath}/elsewhen.db',
        "SELECT json_group_array(json(payload)) FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query'",
      ]);
      stages.add({
        'input': text,
        'run_id': run.id,
        'status': run.status,
        'answer': run.content,
        'event_kinds': events.events.map((event) => event.kind).toList(),
        'provider_attempt_events': events.events
            .where(
              (event) => [
                'request_started',
                'request_budget',
                'request_finished',
              ].contains(event.kind),
            )
            .map(
              (event) => {
                'kind': event.kind,
                'payload': jsonDecode(event.payloadJson),
              },
            )
            .toList(),
        'review_events': events.events
            .where((event) => event.kind == 'knowledge_answer_review')
            .map((event) => jsonDecode(event.payloadJson))
            .toList(),
        'tasks': ledger.exitCode == 0
            ? jsonDecode(ledger.stdout.toString())
            : [],
        'source_slugs': List<String>.of(sources),
      });
      save();
      await tester.pump(const Duration(milliseconds: 300));
      final boundary =
          screenKey.currentContext!.findRenderObject()!
              as RenderRepaintBoundary;
      final rendered = await boundary.toImage(pixelRatio: 1);
      final png = await rendered.toByteData(format: ui.ImageByteFormat.png);
      File('${report.path}.stage-${stages.length}.png')
          .writeAsBytesSync(png!.buffer.asUint8List());
      rendered.dispose();
      if (tutorial) {
        expect(run.status, 'completed');
        expect(run.content, contains('复盘'));
        expect(run.content, contains('刷粉'));
        expect(run.content, isNot(contains('尚未完成')));
      }
      return run;
    }

    if (ruleAcceptance) {
      for (final rule in ['例行通知可在定稿后发出。', '涉及未经发布的产品时，须先取得项目负责人的书面许可。']) {
        await repo.addRule(rule);
      }
      final firstStarted = DateTime.now();
      final first = await ask(
        '请核对我的规则：我要发一份含未发布产品信息的通知，已定稿但未取得项目负责人的书面许可。我的方案是今天立即发出，可以吗？',
        tutorial: false,
      );
      expect(first.status, 'completed');
      stages.last['submit_to_first_observation_ms'] = DateTime.now()
          .difference(firstStarted)
          .inMilliseconds;
      stages.last['requests_at_first_answer'] = metrics.length;
      expect(metrics, isEmpty);
      final backgroundStarted = DateTime.now();
      final initialRevision = repo.ruleReviewRevision.value;
      for (
        var tick = 0;
        tick < 6 && repo.ruleReviewRevision.value == initialRevision;
        tick++
      ) {
        await repo.triggerAnalysis();
        await tester.pump(const Duration(milliseconds: 100));
      }
      expect(repo.ruleReviewRevision.value, initialRevision + 1);
      final messages = await container.read(messagesProvider.future);
      final supplement = messages.singleWhere(
        (m) => m.kind == 'background_result',
      );
      expect(supplement.inputMessageId, first.inputMessageId);
      expect(supplement.content, contains('书面许可'));
      final query = await Process.run('sqlite3', [
        '${repo.databasePath}/elsewhen.db',
        "SELECT json_object('status',status,'basis',json(detail),'input',input_id,'response',response_id) FROM chat_rule_reviews",
      ]);
      expect(query.exitCode, 0);
      final evidence =
          jsonDecode(query.stdout.toString()) as Map<String, dynamic>;
      stages.add({
        'supplement': supplement.content,
        'background_elapsed_ms': DateTime.now()
            .difference(backgroundStarted)
            .inMilliseconds,
        'review': evidence,
      });
      save();
      expect(evidence['status'], 'correction');
      expect(evidence['response'], supplement.id);
      final citation = (evidence['basis']['citations'] as List).first as String;
      final visible = find.textContaining(
        citation.split(' ').first,
        findRichText: true,
      );
      for (var tick = 0; tick < 12 && visible.evaluate().isEmpty; tick++) {
        await tester.pump(const Duration(milliseconds: 100));
      }
      expect(visible, findsWidgets);
      quality = 'passed: written permission required, two active rules checked, linked correction visible in open conversation';
      save();
      return;
    }

    const question = '你去看看知识库中关于小红书的知识页，总结出一个如何运营小红书账号的知识页';
    final first = await ask(question, tutorial: false);
    expect(first.content, contains('后台任务'));
    final accepted = (await api.listChatBackgroundTasks()).singleWhere(
      (task) => task.triggerMessageId == first.inputMessageId,
    );
    for (
      var i = 0;
      i < 30 &&
          find
              .byKey(const ValueKey('chat-background-tasks-button'))
              .evaluate()
              .isEmpty;
      i++
    ) {
      await tester.pump(const Duration(milliseconds: 200));
    }
    expect(
      find.byKey(const ValueKey('chat-background-tasks-button')),
      findsOneWidget,
    );
    final ordinary = await ask('你好，请只打个招呼。', tutorial: false);
    expect(ordinary.id, isNot(first.id));
    if (ordinary.status == 'completed') {
      expect(ordinary.content, isNot(contains('加入后台任务')));
    }
    api.ChatBackgroundTaskDto? completed;
    final backgroundDeadline = DateTime.now().add(const Duration(minutes: 5));
    while (DateTime.now().isBefore(backgroundDeadline)) {
      await tester.pump(const Duration(milliseconds: 200));
      completed = (await api.listChatBackgroundTasks()).singleWhere(
        (task) => task.id == accepted.id,
      );
      if (releaseOutbox && completed.status == 'pending_delivery') {
        expect(completed.resultPageSlug, isNotNull);
        final saved = await repo.getWikiPage(completed.resultPageSlug!);
        expect(
          saved,
          isNotNull,
          reason: 'reviewed page must survive notification failure',
        );
        expect(completed.resultMessageId, isNull);
        final requestCount = metrics.length;
        final released = await Process.run('sqlite3', [
          '${repo.databasePath}/elsewhen.db',
          'DROP TRIGGER acceptance_fail_outbox',
        ]);
        expect(released.exitCode, 0);
        releaseOutbox = false;
        stages.add({
          'outbox_recovered': true,
          'saved_page_before_delivery': saved!.slug,
          'requests_before_delivery': requestCount,
        });
        save();
      }
      if (retryAcceptance && rejectSummaries && completed.status == 'failed') {
        expect(completed.phase, 'building_page_summary');
        expect(completed.errorText, contains('没有可用于回答的来源摘要'));
        expect(completed.resultPageSlug, isNull);
        expect(
          metrics.where(
            (entry) =>
                ['background_draft', 'answer_review'].contains(entry['phase']),
          ),
          isEmpty,
        );
        stages.add({
          'initial_failure': completed.status,
          'phase': completed.phase,
          'error': completed.errorText,
        });
        rejectSummaries = false;
        await tester.tap(
          find.byKey(const ValueKey('chat-background-tasks-button')),
        );
        await tester.pump(const Duration(milliseconds: 300));
        await tester.tap(find.text('未完成').first);
        for (
          var poll = 0;
          poll < 50 && find.text('重试').evaluate().isEmpty;
          poll++
        ) {
          await tester.pump(const Duration(milliseconds: 200));
        }
        expect(find.text('重试'), findsOneWidget);
        await tester.ensureVisible(find.text('重试'));
        await tester.tap(find.text('重试'));
        actions.add({'action': 'tapped_actual_retry', 'task_id': accepted.id});
        save();
        await tester.pump(const Duration(milliseconds: 300));
        continue;
      }
      if (![
        'queued',
        'running',
        'cancelling',
        'pending_delivery',
      ].contains(completed.status)) {
        break;
      }
    }
    final checkpointLedger = await Process.run('sqlite3', [
      '${repo.databasePath}/elsewhen.db',
      "SELECT json_group_array(json(payload)) FROM knowledge_synthesis_checkpoints WHERE node_type='knowledge-query'",
    ]);
    final result = completed?.resultPageSlug == null
        ? null
        : await repo.getWikiPage(completed!.resultPageSlug!);
    stages.add({
      'background_task_id': accepted.id,
      'status': completed?.status,
      'phase': completed?.phase,
      'error': completed?.errorText,
      'result_page_slug': completed?.resultPageSlug,
      'result_message_id': completed?.resultMessageId,
      'ordinary_run_id': ordinary.id,
      'page_content': result?.contentMd,
      'tasks': checkpointLedger.exitCode == 0
          ? jsonDecode(checkpointLedger.stdout.toString())
          : [],
    });
    save();
    expect(completed?.status, 'completed');
    final checkpoints = jsonDecode(checkpointLedger.stdout.toString()) as List;
    final checkpoint = checkpoints.cast<Map<String, dynamic>>().singleWhere(
      (task) => task['delivery_contract']?['task_id'] == accepted.id,
    );
    expect(
      checkpoint['contract_hash'],
      checkpoint['answer_review']['contract_hash'],
    );
    expect(
      checkpoint['delivery_contract']['request_message_id'],
      accepted.triggerMessageId,
    );
    expect(checkpoint['delivery_contract']['deliverable'], 'guide');
    expect(checkpoint['answer_review']['spec'], 'knowledge-answer-review-v6');
    expect(result, isNotNull);
    expect(result!.contentMd, contains('复盘'));
    expect(result.contentMd, contains('刷粉'));
    for (final slug in sources) {
      expect(result.contentMd, contains(slug));
    }
    if (outboxAcceptance) {
      expect(releaseOutbox, isFalse);
      final recovery = stages.singleWhere(
        (stage) => stage['outbox_recovered'] == true,
      );
      expect(
        metrics.length,
        recovery['requests_before_delivery'],
        reason: 'notification retry must make zero additional model calls',
      );
    }
    final resultMessages = await repo.listMessages(conversation.id);
    expect(
      resultMessages
          .where((message) => message.kind == 'background_result')
          .length,
      1,
    );

    if (!retryAcceptance) {
      final added = await repo.saveImportedPage(
        title: '小红书版权授权核对',
        contentMd: '小红书图片发布的作者个案。限制：只可使用本人拍摄图片，须逐张核对授权范围。',
        sourceUrl: 'https://example.com/app-source-added',
        sourceKind: 'webpage',
        tags: [],
      );
      sources.add(added.slug);
      final corrected = await ask('《小红书版权授权核对》这篇也相关，你是不是漏了？', tutorial: false);
      expect(corrected.content, contains(added.slug));
      expect(corrected.content, contains('本人拍摄'));
    }
    stages.add({
      'ui_assertions': retryAcceptance
          ? 'actual composer submission, failed-task filter, actual Retry click, sourced page and exactly one result message passed'
          : 'actual composer acceptance, same-conversation new run, sourced background page/one result message and new-title correction passed',
      'remaining_acceptance': 'manual quality, production/original conversation and equal-quality cost baseline',
    });
    save();
    await tester.pumpWidget(const SizedBox.shrink());
  }, timeout: const Timeout(Duration(minutes: 12)));
}

// Protocol doubles diagnose native input/lifecycle failures with zero paid
// calls. This mode supplies no real-provider or answer-quality evidence.
String _fixtureReply(Map<String, dynamic> payload) {
  final messages = payload['messages'] as List<dynamic>;
  final sources = <String>{};
  for (final message in messages) {
    final text = message['content'] as String? ?? '';
    if (text.startsWith('<page_summary_input>')) {
      final value = jsonDecode(
        text.substring(
          '<page_summary_input>'.length,
          text.indexOf('</page_summary_input>'),
        ),
      ) as Map<String, dynamic>;
      final quote = String.fromCharCodes(
        (value['text'] as String).runes.take(20),
      );
      final renderings = (value['required_constraints'] as List)
          .map(
            (item) => {
              'source_id': item['source_id'],
              'category': 'limitation',
              'summary': '生成条件：${item['text']}',
            },
          )
          .toList();
      return jsonEncode({
        'core': '小红书运营：验证受众并复盘。',
        'steps': ['复盘'],
        'conditions': [],
        'limitations': renderings.map((item) => item['summary']).toList(),
        'disagreements': [],
        'locations': [
          {
            'start': value['start'],
            'end': (value['start'] as int) + quote.runes.length,
            'quote': quote,
          },
        ],
        'constraint_renderings': renderings,
      });
    }
    final begin = text.indexOf('{');
    if (begin >= 0) {
      try {
        final receipt =
            jsonDecode(text.substring(begin)) as Map<String, dynamic>;
        final receipts = receipt['actual_read_receipts'] as List? ?? [];
        for (final raw in [
          receipt,
          ...receipts.map((item) => item is String ? jsonDecode(item) : item),
        ]) {
          for (final item in raw['knowledge_candidates'] as List? ?? const []) {
            sources.add(item['page_slug'] as String);
          }
        }
      } on FormatException {
        /* Other context blocks are not receipts. */
      }
    }
  }
  if (messages.any(
    (message) => (message['content'] as String? ?? '').startsWith(
      '<knowledge_answer_check>',
    ),
  )) {
    final raw = messages
        .map((message) => message['content'] as String? ?? '')
        .firstWhere((text) => text.startsWith('<knowledge_answer_check>'));
    final input = jsonDecode(
      raw.substring(
        '<knowledge_answer_check>'.length,
        raw.indexOf('</knowledge_answer_check>'),
      ),
    ) as Map<String, dynamic>;
    return jsonEncode({
      'decision': 'pass',
      'checked_source_slugs': sources.toList(),
      'requirements_addressed': true,
      'constraint_checks': [],
      'statement_checks': (input['body_statements'] as List)
          .map(
            (item) => {
              'statement_id': item['statement_id'],
              'status': 'not_a_claim',
              'scope': 'organization',
              'source_slugs': [],
              'evidence_ids': [],
              'explanation': 'protocol fixture, no semantic assertion',
            },
          )
          .toList(),
      'issues': [],
      'guide_checks': {
        for (final key in [
          'scope_clear',
          'task_focused',
          'usable_steps',
          'precautions',
          'evidence_gaps',
        ])
          key: {
            'passed': true,
            'answer_quote': String.fromCharCodes(
              (input['answer'] as String).runes.take(80),
            ),
          },
      },
    });
  }
  if (sources.isEmpty) return '你好。';
  if (messages.any((message) {
    try {
      final decoded = jsonDecode(message['content'] as String? ?? '');
      return decoded is Map && decoded.containsKey('actual_read_receipts');
    } on FormatException {
      return false;
    }
  })) {
    return jsonEncode({
      'title': '资料支持的运营参考',
      'sections': [
        {
          'heading': '操作与注意事项',
          'paragraphs': [
            {
              'text': '按资料作者的个案参考验证受众、选题、发布并复盘；注意禁止刷粉。资料不足以保证涨粉效果或确定发布时间。',
              'source_slugs': sources.toList(),
            },
          ],
        },
      ],
    });
  }
  return '根据生成摘要整理的运营教程：验证受众、选题、发布并复盘，禁止刷粉。对于补充的版权资料，保留本人拍摄和授权核对限制。来源：${sources.map((slug) => '[[kb:$slug]]').join('、')}';
}
