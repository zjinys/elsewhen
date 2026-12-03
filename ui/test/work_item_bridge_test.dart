import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';

import 'support/isolated_bridge.dart';

void main() {
  test('isolated bridge separates discussion and preserves immutable task outcomes', () async {
    final repo = await createIsolatedBridge();
    final todo = await repo.createTodo(title: '备份恢复验证');
    expect(todo.discussionPageId, isNull);
    final page = await repo.openTodoWorkItem(todo.id);
    expect(page.kind, 'work_item');
    expect((await repo.openTodoWorkItem(todo.id)).id, page.id);
    expect((await repo.getDiscussionTodo(page.id))?.id, todo.id);
    final event = await repo.recordTodoResult(
      todo.id,
      '恢复抽样通过',
      'bridge-result',
    );
    expect(
      await repo.recordTodoResult(todo.id, '恢复抽样通过', 'bridge-result'),
      event,
    );
    await expectLater(
      repo.recordTodoResult(todo.id, '另一个结果', 'bridge-result'),
      throwsA(anything),
    );
    final results = jsonDecode(await repo.getTodoResults(todo.id));
    expect(results['results'].length, 1);
    expect(results['results'][0]['context']['status'], 'open');
    final correction = await repo.recordTodoResult(
      todo.id,
      '更正：恢复失败',
      'bridge-correction',
      correctsEventId: event,
    );
    expect(correction, isNot(event));
    final afterCorrection = jsonDecode(await repo.getTodoResults(todo.id));
    expect(
      (afterCorrection['results'] as List).any(
        (row) => row['corrected'] == true,
      ),
      isTrue,
    );
    await repo.updateTodoStatus(todo.id, 'archived');
    expect((await repo.getDiscussionTodo(page.id))?.status.name, 'archived');
    await repo.deleteTodo(todo.id);
    expect(await repo.getDiscussionTodo(page.id), isNull);
    expect(await repo.getWikiPage(page.slug), isNotNull);
    expect(jsonDecode(await repo.getTodoResults(todo.id))['results'].length, 2);
  });
}
