import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:elsewhen_ui/bridge/rust_bridge_repository.dart';
import 'package:elsewhen_ui/models/conversation.dart';
import 'package:elsewhen_ui/providers/conversation_provider.dart';
import 'package:elsewhen_ui/providers/state_holder.dart';
import 'package:elsewhen_ui/providers/wiki_provider.dart';
import 'package:elsewhen_ui/widgets/message_area.dart';

void main() {
  Finder inputFinder() => find.byWidgetPredicate(
        (widget) =>
            widget is TextField &&
            (widget.decoration?.hintText == '输入消息...' ||
                widget.decoration?.hintText == '随手记录事实，回车直接存入不可变账本...' ||
                widget.decoration?.hintText?.startsWith('AI 正在思考') == true),
      );

  testWidgets('切换页面再切回对话时保留输入框文本、光标与记事模式', (tester) async {
    final repo = _FakeConversationRepo();
    final container = ProviderContainer(
      overrides: [
        conversationRepositoryProvider.overrideWithValue(repo),
        selectedConversationIdProvider.overrideWith(
          () => StateHolder('conv-1'),
        ),
        messagesProvider.overrideWith((ref) async => <Message>[]),
      ],
    );
    addTearDown(container.dispose);

    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: const MaterialApp(home: Scaffold(body: _TabSwitchHarness())),
      ),
    );
    await tester.pump();

    await tester.enterText(inputFinder(), '未发送的草稿内容');
    await tester.pump();

    // 移动光标到中间，顺带切换到随手记事模式
    final controller = tester.widget<TextField>(inputFinder()).controller!;
    controller.selection = const TextSelection.collapsed(offset: 3);
    await tester.tap(find.text('AI 对话'));
    await tester.pump();
    expect(find.text('随手记事 (直存账本)'), findsOneWidget);

    // 切到其他页面（卸载 MessageArea）
    container.read(sidebarTabProvider.notifier).set(SidebarTab.wiki);
    await tester.pump();
    expect(find.byType(MessageArea), findsNothing);
    expect(find.text('其他页面'), findsOneWidget);

    // 再切回对话页面（重新挂载 MessageArea）
    container.read(sidebarTabProvider.notifier).set(SidebarTab.conversation);
    await tester.pump();

    final restoredController =
        tester.widget<TextField>(inputFinder()).controller!;
    expect(restoredController.text, '未发送的草稿内容');
    expect(restoredController.selection, const TextSelection.collapsed(offset: 3));
    expect(find.text('随手记事 (直存账本)'), findsOneWidget);
  });

  testWidgets('不同会话的草稿互不串味，发送成功后清草稿、失败时保留', (tester) async {
    final repo = _FakeConversationRepo();
    final container = ProviderContainer(
      overrides: [
        conversationRepositoryProvider.overrideWithValue(repo),
        selectedConversationIdProvider.overrideWith(
          () => StateHolder('conv-1'),
        ),
        messagesProvider.overrideWith((ref) async => <Message>[]),
      ],
    );
    addTearDown(container.dispose);

    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: const MaterialApp(home: Scaffold(body: _TabSwitchHarness())),
      ),
    );
    await tester.pump();

    // conv-1 输入草稿
    await tester.enterText(inputFinder(), 'conv-1 草稿');
    await tester.pump();

    // 切到 conv-2，输入另一份草稿
    container.read(selectedConversationIdProvider.notifier).set('conv-2');
    await tester.pump();
    expect(tester.widget<TextField>(inputFinder()).controller!.text, isEmpty);

    await tester.enterText(inputFinder(), 'fail-send');
    await tester.pump();

    // 切回 conv-1，原草稿仍在
    container.read(selectedConversationIdProvider.notifier).set('conv-1');
    await tester.pump();
    expect(
      tester.widget<TextField>(inputFinder()).controller!.text,
      'conv-1 草稿',
    );

    // 切到 conv-2 提交失败后切走再切回，失败文本仍在
    container.read(selectedConversationIdProvider.notifier).set('conv-2');
    await tester.pump();
    await tester.tap(find.byIcon(Icons.arrow_upward));
    await tester.pump();
    container.read(sidebarTabProvider.notifier).set(SidebarTab.goal);
    await tester.pump();
    container.read(sidebarTabProvider.notifier).set(SidebarTab.conversation);
    await tester.pump();
    expect(
      tester.widget<TextField>(inputFinder()).controller!.text,
      'fail-send',
    );

    // 切回 conv-1 开启随手记事并发送（异步完成前切走），成功后文本应清空且记事模式保留
    container.read(selectedConversationIdProvider.notifier).set('conv-1');
    await tester.pump();
    await tester.tap(find.text('AI 对话'));
    await tester.pump();
    repo.pendingSend = Completer<Message>();
    await tester.tap(find.byIcon(Icons.arrow_upward));
    await tester.pump();

    container.read(sidebarTabProvider.notifier).set(SidebarTab.wiki);
    await tester.pump();
    repo.pendingSend!.complete(
      Message(
        id: 'm-ok',
        conversationId: 'conv-1',
        role: MessageRole.user,
        content: 'conv-1 草稿',
        createdAt: DateTime.now(),
      ),
    );
    await tester.pump();

    container.read(sidebarTabProvider.notifier).set(SidebarTab.conversation);
    await tester.pump();
    expect(tester.widget<TextField>(inputFinder()).controller!.text, isEmpty);
    expect(find.text('随手记事 (直存账本)'), findsOneWidget);
  });
}

class _TabSwitchHarness extends ConsumerWidget {
  const _TabSwitchHarness();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final tab = ref.watch(sidebarTabProvider);
    return switch (tab) {
      SidebarTab.conversation => const MessageArea(),
      _ => const Center(child: Text('其他页面')),
    };
  }
}

class _FakeConversationRepo extends ConversationRepository {
  _FakeConversationRepo() : super(RustBridgeRepository());

  Completer<Message>? pendingSend;
  final List<Message> _sent = [];

  @override
  Future<Message> sendMessage(
    String conversationId,
    String content, {
    String? idempotencyKey,
  }) async {
    if (pendingSend != null) {
      final msg = await pendingSend!.future;
      pendingSend = null;
      _sent.add(msg);
      return msg;
    }
    if (content == 'fail-send') {
      throw Exception('写库失败(模拟)');
    }
    final msg = Message(
      id: 'm${_sent.length + 1}',
      conversationId: conversationId,
      role: MessageRole.user,
      content: content,
      createdAt: DateTime.now(),
    );
    _sent.add(msg);
    return msg;
  }

  @override
  Future<List<Message>> getMessages(String conversationId) async =>
      _sent.where((m) => m.conversationId == conversationId).toList();

  @override
  Future<String> generateReply(String conversationId) async => 'ok';
}
