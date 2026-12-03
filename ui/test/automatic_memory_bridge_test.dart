import 'dart:convert';
import 'dart:io';

import 'package:elsewhen_ui/bridge/api.dart' as api;
import 'package:flutter_test/flutter_test.dart';

import 'support/isolated_bridge.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  test(
    'real bridge retires expired prose across reopen and preserves history',
    () async {
      final repo = await createIsolatedBridge();
      final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      addTearDown(() => server.close(force: true));
      final chatRequests = <Map>[];
      server.listen((request) async {
        final body = jsonDecode(await utf8.decoder.bind(request).join()) as Map;
        final messages = body['messages'] as List;
        final isMemory = messages.first['content'].toString().contains(
          'Maintain a concise, coherent personal memory',
        );
        String content;
        if (isMemory) {
          final input = jsonDecode(messages.last['content'] as String) as Map;
          content = jsonEncode({
            'paragraphs': [
              {
                'text': '你偏好简洁直接的回答。',
                'sources': [input['input']],
                'lifetime': {'kind': 'stable'},
              },
              {
                'text': '2020年1月筹备发布。',
                'sources': [input['input']],
                'lifetime': {
                  'kind': 'temporary',
                  'expires_at': '2020-02-01T00:00:00Z',
                },
              },
            ],
          });
        } else {
          chatRequests.add(body);
          content = '我会先给结论。';
        }
        request.response.headers.contentType = ContentType.json;
        request.response.write(
          jsonEncode({
            'model': 'fixture',
            'choices': [
              {
                'message': {'role': 'assistant', 'content': content},
                'finish_reason': 'stop',
              },
            ],
          }),
        );
        await request.response.close();
      });
      await api.updateAiProviderConfig(
        baseUrl: 'http://127.0.0.1:${server.port}/v1',
        model: 'fixture',
        apiKey: 'fixture',
      );
      final conversation = await api.createConversation(title: 'memory');
      await api.sendMessage(
        conversationId: conversation.id,
        role: 'user',
        content: '我偏好简洁直接的回答。2020年1月我在筹备发布。',
      );
      await api.tickKnowledgeInsights();
      final document = jsonDecode(await repo.getPersonalMemory()) as Map;
      expect(document['text'], '你偏好简洁直接的回答。');
      expect(document['paragraphs'][0]['manual'], false);
      expect(document['paragraphs'], hasLength(1));
      expect(document['forgotten'], isEmpty);
      await reinitializeIsolatedBridge(repo);
      final reopened = jsonDecode(await repo.getPersonalMemory()) as Map;
      expect(reopened['text'], document['text']);
      expect(reopened['revision'], document['revision']);
      final originals = await api.listMessages(conversationId: conversation.id);
      expect(originals.single.content, contains('2020年1月我在筹备发布'));

      await api.generateReply(conversationId: conversation.id);
      expect(chatRequests, isNotEmpty);
      final sent = jsonEncode(chatRequests.last['messages']);
      expect(sent, contains(document['revision'] as String));
      expect(sent, contains(document['text'] as String));
      expect(sent, isNot(contains('2020年1月筹备发布。')));
      final messages = await api.listMessages(conversationId: conversation.id);
      final answer = messages.lastWhere(
        (message) => message.role == 'assistant',
      );
      final usage = jsonDecode(
        await repo.getMessageMemoryUsage(conversation.id, answer.id),
      ) as Map;
      expect(usage['recorded'], true);
      final used = (usage['attempts'] as List).expand(
        (attempt) => attempt['narrative_memory'] as List? ?? [],
      );
      expect(
        used.any((memory) => memory['revision'] == document['revision']),
        true,
      );
    },
  );
}
