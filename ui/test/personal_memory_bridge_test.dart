import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';

import 'support/isolated_bridge.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  test(
    'real bridge edits and forgets revision-bound narrative without approvals',
    () async {
      final repo = await createIsolatedBridge();
      var memory = jsonDecode(await repo.getPersonalMemory()) as Map;
      expect(memory['text'], isEmpty);
      await repo.editPersonalMemory(memory['revision'] as String, '我偏好先看结论。');
      memory = jsonDecode(await repo.getPersonalMemory()) as Map;
      expect(memory['text'], '我偏好先看结论。');
      expect(memory['paragraphs'][0]['manual'], true);
      await expectLater(
        repo.editPersonalMemory('empty', '旧版本覆盖'),
        throwsA(anything),
      );
      final paragraphId = memory['paragraphs'][0]['id'] as String;
      await repo.forgetPersonalMemory(
        memory['revision'] as String,
        paragraphId,
      );
      memory = jsonDecode(await repo.getPersonalMemory()) as Map;
      expect(memory['text'], isEmpty);
      expect(memory['forgotten'][0]['id'], paragraphId);
      await repo.restorePersonalMemory(
        memory['revision'] as String,
        paragraphId,
      );
      memory = jsonDecode(await repo.getPersonalMemory()) as Map;
      expect(memory['text'], '我偏好先看结论。');
      expect(memory['forgotten'], isEmpty);
    },
  );
}
