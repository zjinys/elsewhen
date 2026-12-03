import 'package:elsewhen_ui/bridge/api.dart';
import 'package:elsewhen_ui/bridge/rust_bridge_repository.dart';
import 'package:elsewhen_ui/l10n/app_localizations.dart';
import 'package:elsewhen_ui/providers/conversation_provider.dart';
import 'package:elsewhen_ui/widgets/chat_background_tasks.dart';
import 'package:elsewhen_ui/widgets/chat_companion_workspace.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/localizations.dart';

ChatBackgroundTaskDto task(String id, String status, {String? page}) =>
    ChatBackgroundTaskDto(
      id: id,
      conversationId: 'conversation-$id',
      conversationTitle: '会话 $id',
      triggerMessageId: 'input-$id',
      title: '整理教程 $id',
      status: status,
      phase: status,
      progressJson: '{"requests":3}',
      resultPageSlug: page,
      createdAt: '2026-11-26T00:00:00Z',
      unread: true,
    );

class _Bridge extends RustBridgeRepository {
  List<ChatBackgroundTaskDto> tasks = [];
  final cancelled = <String>[];
  final acknowledged = <String>[];
  final retried = <String>[];
  @override
  bool get supportsChatBackgroundTasks => true;
  @override
  Future<List<ChatBackgroundTaskDto>> listChatBackgroundTasks() async => tasks;
  @override
  Future<void> cancelChatBackgroundTask(String id) async {
    cancelled.add(id);
    tasks = tasks.where((t) => t.id != id).toList();
  }

  @override
  Future<void> acknowledgeChatBackgroundTask(String id) async {
    acknowledged.add(id);
    tasks = [
      for (final t in tasks)
        if (t.id == id)
          ChatBackgroundTaskDto(
            id: t.id,
            conversationId: t.conversationId,
            conversationTitle: t.conversationTitle,
            triggerMessageId: t.triggerMessageId,
            title: t.title,
            status: t.status,
            phase: t.phase,
            progressJson: t.progressJson,
            resultPageSlug: t.resultPageSlug,
            resultMessageId: t.resultMessageId,
            errorText: t.errorText,
            createdAt: t.createdAt,
            startedAt: t.startedAt,
            finishedAt: t.finishedAt,
            unread: false,
          )
        else
          t,
    ];
  }

  @override
  Future<void> retryChatBackgroundTask(String id) async {
    retried.add(id);
    tasks = [
      for (final t in tasks)
        if (t.id == id)
          ChatBackgroundTaskDto(
            id: t.id,
            conversationId: t.conversationId,
            conversationTitle: t.conversationTitle,
            triggerMessageId: t.triggerMessageId,
            title: t.title,
            status: 'queued',
            phase: 'queued',
            progressJson: t.progressJson,
            createdAt: t.createdAt,
            unread: true,
          )
        else
          t,
    ];
  }
}

void main() {
  Future<ProviderContainer> mount(WidgetTester tester, _Bridge bridge) async {
    final container = ProviderContainer(
      overrides: [storageRepositoryProvider.overrideWithValue(bridge)],
    );
    addTearDown(() async {
      await tester.pumpWidget(const SizedBox.shrink());
      container.dispose();
    });
    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp(
          locale: const Locale('zh'),
          supportedLocales: AppLocalizations.supportedLocales,
          localizationsDelegates: appTestLocalizationDelegates,
          home: const Scaffold(body: ChatBackgroundTasksButton()),
        ),
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    return container;
  }

  testWidgets('empty list has no entry', (tester) async {
    await mount(tester, _Bridge());
    expect(
      find.byKey(const ValueKey('chat-background-tasks-button')),
      findsNothing,
    );
  });
  testWidgets('running task explains bounded evidence repair', (tester) async {
    final bridge = _Bridge()
      ..tasks = [
        ChatBackgroundTaskDto(
          id: 'repair',
          conversationId: 'conversation-repair',
          conversationTitle: '资料整理',
          triggerMessageId: 'input-repair',
          title: '整理教程',
          status: 'running',
          phase: 'verifying_evidence',
          progressJson: '{"requests":4,"repair_action":"verify_evidence"}',
          createdAt: '2026-11-29T00:00:00Z',
          unread: true,
        ),
      ];
    await mount(tester, bridge);
    await tester.tap(
      find.byKey(const ValueKey('chat-background-tasks-button')),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.textContaining('补读已定位的依据'), findsOneWidget);
    expect(find.textContaining('核验具体资料缺口'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });
  testWidgets(
    'one running task, queued cancellation and conversation navigation',
    (tester) async {
      final bridge = _Bridge()
        ..tasks = [task('first', 'running'), task('second', 'queued')];
      final container = await mount(tester, bridge);
      expect(find.text('运行中 · 1 排队'), findsOneWidget);
      await tester.tap(
        find.byKey(const ValueKey('chat-background-tasks-button')),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));
      expect(find.text('1. 整理教程 second'), findsOneWidget);
      expect(find.text('停止'), findsOneWidget);
      await tester.tap(find.text('取消排队'));
      await tester.pump();
      await tester.pump();
      expect(bridge.cancelled, ['second']);
      await tester.tap(find.text('前往对话').first);
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));
      expect(
        container.read(selectedConversationIdProvider),
        'conversation-first',
      );
    },
  );
  testWidgets('unread result opens original conversation and clears badge', (
    tester,
  ) async {
    final bridge = _Bridge()
      ..tasks = [task('done', 'completed', page: 'query-result-page')];
    final container = await mount(tester, bridge);
    expect(find.byType(Badge), findsOneWidget);
    expect(find.text('任务结果 1'), findsNothing);
    await tester.tap(
      find.byKey(const ValueKey('chat-background-tasks-button')),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    // 默认停在「进行中」tab，提供直达已完成任务的快捷切换入口
    expect(find.text('进行中'), findsOneWidget);
    expect(find.text('当前没有运行中或排队中的任务'), findsOneWidget);
    await tester.tap(find.text('查看已完成任务 (1)'));
    await tester.pump();
    await tester.pump();
    expect(find.text('打开知识页'), findsOneWidget);
    await tester.tap(find.text('前往对话'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    expect(bridge.acknowledged, ['done']);
    expect(container.read(selectedConversationIdProvider), 'conversation-done');
    // 已读后仍以极简图标入口保留近期历史，未读红点消除
    expect(
      find.byKey(const ValueKey('chat-background-tasks-button')),
      findsOneWidget,
    );
    expect(find.byType(Badge), findsNothing);
  });

  testWidgets(
    'generated page is completed while its conversation notification waits',
    (tester) async {
      final bridge = _Bridge()
        ..tasks = [
          task('ready', 'pending_delivery', page: 'query-result-page'),
        ];
      await mount(tester, bridge);
      await tester.tap(
        find.byKey(const ValueKey('chat-background-tasks-button')),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));
      await tester.tap(find.text('已完成'));
      await tester.pump();
      expect(find.text('已生成'), findsOneWidget);
      expect(find.textContaining('知识页可打开'), findsOneWidget);
      expect(find.text('打开知识页'), findsOneWidget);
      expect(find.text('停止'), findsNothing);
    },
  );

  testWidgets(
    'renders failed tab newest-first with pretty time, stays reachable, and retries back to active',
    (tester) async {
      final now = DateTime.now().toUtc();
      final olderFailTime = now
          .subtract(const Duration(hours: 2))
          .toIso8601String();
      final newerFailTime = now
          .subtract(const Duration(minutes: 3))
          .toIso8601String();
      final bridge = _Bridge()
        ..tasks = [
          ChatBackgroundTaskDto(
            id: 'err-old',
            conversationId: 'conversation-err',
            conversationTitle: '异常测试会话',
            triggerMessageId: 'input-old',
            title: '更早失败的任务',
            status: 'failed',
            phase: 'failed',
            progressJson: '{}',
            errorText: '旧错误',
            createdAt: olderFailTime,
            finishedAt: olderFailTime,
            unread: false,
          ),
          ChatBackgroundTaskDto(
            id: 'err-new',
            conversationId: 'conversation-err',
            conversationTitle: '异常测试会话',
            triggerMessageId: 'input-new',
            title: '最新失败的任务',
            status: 'failed',
            phase: 'failed',
            progressJson: 'not-json',
            errorText: '模型额度已耗尽',
            createdAt: newerFailTime,
            finishedAt: newerFailTime,
            unread: true,
          ),
        ];
      await mount(tester, bridge);
      // 闲置失败态只放单图标 + Badge 点与明确 tooltip，不再显示模糊的「失败 1」计数
      expect(find.text('失败 1'), findsNothing);
      expect(find.byType(Badge), findsOneWidget);
      expect(find.byTooltip('后台任务 · 上次运行失败：「最新失败的任务」'), findsOneWidget);
      await tester.tap(
        find.byKey(const ValueKey('chat-background-tasks-button')),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));
      // 缺省停在「进行中」；切换到「未完成」后按最新失败倒序展示并带 pretty time
      expect(find.text('当前没有运行中或排队中的任务'), findsOneWidget);
      await tester.tap(find.text('查看未完成任务 (2)'));
      await tester.pump();
      await tester.pump();
      expect(find.text('模型额度已耗尽'), findsOneWidget);
      expect(find.textContaining('分钟前'), findsOneWidget);
      expect(find.textContaining('小时前'), findsOneWidget);
      final newY = tester.getTopLeft(find.text('最新失败的任务')).dy;
      final oldY = tester.getTopLeft(find.text('更早失败的任务')).dy;
      expect(newY, lessThan(oldY));

      // 对最新失败点已阅后，仍可在列表看到，且点「重试」后切回「进行中」可见排队中
      await tester.tap(find.text('已阅'));
      await tester.pump();
      await tester.pump();
      expect(bridge.acknowledged, ['err-new']);
      expect(find.text('已阅'), findsNothing);
      expect(
        find.byKey(const ValueKey('chat-background-tasks-button')),
        findsOneWidget,
      );

      await tester.tap(find.text('重试').first);
      await tester.pump();
      await tester.pump();
      expect(bridge.retried, ['err-new']);
      await tester.tap(find.text('进行中'));
      await tester.pump();
      await tester.pump();
      expect(find.text('1. 最新失败的任务'), findsOneWidget);
      expect(find.text('排队中'), findsOneWidget);
      expect(tester.takeException(), isNull);
    },
  );

  testWidgets(
    'opens and toggles inside ChatCompanionWorkspace like other NowStatus actions',
    (tester) async {
      final bridge = _Bridge()..tasks = [task('first', 'running')];
      final container = ProviderContainer(
        overrides: [storageRepositoryProvider.overrideWithValue(bridge)],
      );
      addTearDown(() async {
        await tester.pumpWidget(const SizedBox.shrink());
        container.dispose();
      });
      tester.view.physicalSize = const Size(1280, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            locale: const Locale('zh'),
            supportedLocales: AppLocalizations.supportedLocales,
            localizationsDelegates: appTestLocalizationDelegates,
            home: const Scaffold(
              body: ChatCompanionWorkspace(
                child: Align(
                  alignment: Alignment.topLeft,
                  child: ChatBackgroundTasksButton(),
                ),
              ),
            ),
          ),
        ),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 100));

      await tester.tap(
        find.byKey(const ValueKey('chat-background-tasks-button')),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 200));

      expect(container.read(activeCompanionIdProvider), 'background_tasks');
      expect(find.text('对话后台任务'), findsOneWidget);
      expect(find.text('整理教程 first'), findsOneWidget);
      expect(find.text('前往对话'), findsOneWidget);

      // 切到该任务所属会话内时，不再展示冗余的「前往对话」按钮和重复会话名
      container
          .read(selectedConversationIdProvider.notifier)
          .set('conversation-first');
      await tester.pump();
      await tester.tap(
        find.byKey(const ValueKey('chat-background-tasks-button')),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 200));
      expect(find.text('整理教程 first'), findsOneWidget);
      expect(find.text('前往对话'), findsNothing);
      expect(find.textContaining('会话 first'), findsNothing);

      await tester.tap(
        find.byKey(const ValueKey('chat-background-tasks-button')),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 200));
      expect(container.read(activeCompanionIdProvider), isNull);
      expect(find.text('整理教程 first'), findsNothing);
    },
  );
}
