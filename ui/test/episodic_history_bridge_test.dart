import 'dart:convert';

import 'package:crypto/crypto.dart';
import 'package:elsewhen_ui/bridge/api.dart' as api;
import 'package:flutter_test/flutter_test.dart';

import 'support/isolated_bridge.dart';

void main() {
  test(
    'isolated bridge checks original version and archive boundary',
    () async {
      final repo = await createIsolatedBridge();
      final target = await api.createConversation(title: '当前讨论');
      final source = await api.createConversation(title: '过去的方案');
      final message = await api.sendMessage(
        conversationId: source.id,
        role: 'user',
        content: '当时预算有限，尚未决定',
      );
      final version = sha256
          .convert(
            utf8.encode(
              jsonEncode([
                message.id,
                message.conversationId,
                message.role,
                message.content,
                message.createdAt,
                message.parentMessageId,
                message.inputMessageId,
              ]),
            ),
          )
          .toString();
      final data = jsonDecode(
        await repo.readEpisodicHistory(
          target.id,
          source.id,
          message.id,
          version,
          0,
        ),
      );
      expect(data['messages'][0]['excerpt'], message.content);
      await expectLater(
        repo.readEpisodicHistory(
          target.id,
          source.id,
          message.id,
          'old-version',
          0,
        ),
        throwsA(anything),
      );
      await api.setConversationArchived(
        conversationId: source.id,
        archived: true,
      );
      await expectLater(
        repo.readEpisodicHistory(target.id, source.id, message.id, version, 0),
        throwsA(anything),
      );
    },
  );
}
