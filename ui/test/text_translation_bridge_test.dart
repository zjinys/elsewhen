import 'dart:convert';
import 'dart:io';

import 'package:elsewhen_ui/bridge/api.dart' as api;
import 'package:flutter_test/flutter_test.dart';

import 'support/isolated_bridge.dart';

void main() {
  test(
    'translation crosses the real bridge without creating a conversation',
    () async {
      await createIsolatedBridge();
      final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      addTearDown(() => server.close(force: true));
      final requests = <Map<String, dynamic>>[];
      server.listen((request) async {
        requests.add(
          jsonDecode(await utf8.decoder.bind(request).join())
              as Map<String, dynamic>,
        );
        request.response.headers.contentType = ContentType.json;
        request.response.write(
          jsonEncode({
            'id': 'translation-fixture',
            'model': 'gpt-4o',
            'choices': [
              {
                'index': 0,
                'message': {
                  'role': 'assistant',
                  'content': '在 Mac 和 Chrome 中，直接在输入位置翻译并润色文本。',
                },
                'finish_reason': 'stop',
              },
            ],
            'usage': {
              'prompt_tokens': 70,
              'completion_tokens': 25,
              'total_tokens': 95,
            },
          }),
        );
        await request.response.close();
      });
      await api.updateAiProviderConfig(
        baseUrl: 'http://127.0.0.1:${server.port}/v1',
        model: 'gpt-4o',
        apiKey: 'synthetic',
      );
      const original =
          'Translate and refine text where you type, on Mac and Chrome';
      final translated = await api.translateText(
        text: original,
        targetLocale: 'zh',
      );
      expect(translated, '在 Mac 和 Chrome 中，直接在输入位置翻译并润色文本。');
      expect(requests, hasLength(1));
      expect(requests.single['tools'], isNull);
      final messages = requests.single['messages'] as List<dynamic>;
      expect(messages, hasLength(2));
      expect(messages.first['role'], 'system');
      expect(messages.first['content'], contains('zh-Hans'));
      expect(messages.last['content'], original);
      expect(await api.listConversations(), isEmpty);
      // A fresh call (as after remounting the reader) is served from SQLite.
      expect(
        await api.translateText(text: original, targetLocale: 'zh-Hans'),
        translated,
      );
      expect(requests, hasLength(1));
      final longSource = List.generate(
        80,
        (i) => 'Paragraph $i: ${'long source text ' * 40}',
      ).join('\n\n');
      final longResult = await api.translateText(
        text: longSource,
        targetLocale: 'zh',
      );
      expect(longResult, isNotEmpty);
      final longRequests = requests.skip(1).toList();
      expect(longRequests.length, greaterThan(1));
      expect(
        longRequests.every(
          (r) =>
              utf8
                  .encode((r['messages'] as List).last['content'] as String)
                  .length <=
              4096,
        ),
        isTrue,
      );
      final calls = requests.length;
      expect(
        await api.translateText(text: longSource, targetLocale: 'zh'),
        longResult,
      );
      expect(requests.length, calls);
      await server.close(force: true);
      // Reading the saved full artifact also works without a reachable model.
      expect(
        await api.translateText(text: longSource, targetLocale: 'zh'),
        longResult,
      );
    },
  );
}
