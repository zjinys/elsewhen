import '../l10n/notice_messages.dart';
import '../l10n/app_localizations.dart';

import 'dart:async';
import 'chat_background_tasks_provider.dart';
import 'dart:convert';
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../bridge/api.dart';
import '../bridge/rust_bridge_repository.dart';
import '../models/conversation.dart';
import '../sync/sync_keep_alive.dart';
import '../utils/dismissed_runs_store.dart';
import 'conversation_provider.dart';
import 'todo_provider.dart';
import 'wiki_provider.dart';
import 'tool_progress_details.dart';

bool chatRunIsActive(String status) =>
    const {'preparing', 'running', 'cancelling'}.contains(status);

class ChatToolProgress {
  final String id;
  final String name;
  final String outcome;
  final String details;
  final Object? content;
  const ChatToolProgress(
    this.id,
    this.name,
    this.outcome,
    this.details, {
    this.content,
  });
  String localizedDetails(AppLocalizations strings) => content == null
      ? (resolveNotice(details, strings) ??
            toolProgressDetails(name, outcome, null, localizations: strings))
      : toolProgressDetails(name, outcome, content, localizations: strings);
}

class ChatRunView {
  final ChatRunDto? run;
  final String phase;
  final String draft;
  final List<ChatToolProgress> tools;
  final bool restoring;
  final bool starting;
  final bool stopping;
  final String? connectionError;
  final String? pendingInputId;
  final bool historyResynced;

  const ChatRunView({
    this.run,
    this.phase = 'preparing',
    this.draft = '',
    this.tools = const [],
    this.restoring = false,
    this.starting = false,
    this.stopping = false,
    this.connectionError,
    this.pendingInputId,
    this.historyResynced = false,
  });

  bool get active => run != null && chatRunIsActive(run!.status);
  bool get busy =>
      active ||
      starting ||
      restoring ||
      pendingInputId != null ||
      connectionError != null;
  bool get canRetry =>
      !busy &&
      run != null &&
      const {'failed', 'cancelled', 'interrupted'}.contains(run!.status);
}

/// One bounded observer per conversation. Disposing only stops observation;
/// only an explicit stop request may change the durable Rust run.
class ChatRunController extends ChangeNotifier {
  ChatRunController(
    this.repository,
    this.conversationId, {
    this.pollInterval = const Duration(milliseconds: 300),
    this.onTerminal,
    this.onProposal,
  });

  final ConversationRepository repository;
  final String conversationId;
  final Duration pollInterval;
  final VoidCallback? onTerminal;
  final VoidCallback? onProposal;
  ChatRunDto? _run;
  final Map<String, ChatToolProgress> _tools = {};
  String _phase = 'preparing';
  String _draft = '';
  int _draftSequence = 0;
  int _cursor = 0;
  bool _restoring = false;
  bool _starting = false;
  bool _stopping = false;
  bool _polling = false;
  bool _disposed = false;
  bool _historyResynced = false;
  String? _connectionError;
  String? _pendingInputId;
  String? _pendingKey;
  String? _notifiedTerminal;
  Timer? _timer;
  int _epoch = 0;
  int _ticks = 0;

  ChatRunView get state => ChatRunView(
    run: _run,
    phase: _phase,
    draft: _draft,
    tools: List.unmodifiable(_tools.values),
    restoring: _restoring,
    starting: _starting,
    stopping: _stopping,
    connectionError: _connectionError,
    pendingInputId: _pendingInputId,
    historyResynced: _historyResynced,
  );

  void _notify() {
    if (!_disposed) notifyListeners();
  }

  bool _current(int epoch) => !_disposed && epoch == _epoch;

  /// 生成期间挂前台服务，防 OPPO/一加等 ROM 冻结后台进程。
  ///
  /// 实测（2026-10-31）：用户发消息后切走/锁屏，OplusHansManager 冻结进程，
  /// tokio 计时器停摆，渠道 60s 超时不触发，生成无限期挂死。带常驻通知的
  /// FGS 进程默认豁免冻结；run 进入终态或控制器销毁时立即释放，不做常驻保活。
  void _syncKeepAlive() {
    final run = _run;
    final active = !_disposed && run != null && chatRunIsActive(run.status);
    if (active) {
      SyncKeepAlive.hold(
        'chat-run-$conversationId',
        text: appNotice('l6GeneratingAReplyItContinuesWhence0b9'),
      );
    } else {
      SyncKeepAlive.release('chat-run-$conversationId');
    }
  }

  void _acceptSnapshot(ChatRunDto? snapshot, {bool replace = false}) {
    if (snapshot != null && snapshot.conversationId != conversationId) {
      throw StateError('wrong conversation');
    }
    final previous = _run;
    if (previous != null && snapshot != null) {
      if ((!replace && previous.id != snapshot.id) ||
          (previous.id == snapshot.id &&
              (snapshot.sequence < previous.sequence ||
                  (!chatRunIsActive(previous.status) &&
                      snapshot.status != previous.status)))) {
        return;
      }
    }
    if (snapshot?.id != previous?.id) {
      _cursor = 0;
      _draftSequence = 0;
      _tools.clear();
      _historyResynced = false;
    }
    _run = snapshot;
    if (snapshot == null) {
      _draft = '';
      _tools.clear();
      return;
    }
    if (snapshot.sequence >= _draftSequence) {
      _draft = snapshot.content;
      _draftSequence = snapshot.sequence;
      _phase = snapshot.phase;
    }
    if (!chatRunIsActive(snapshot.status) && _notifiedTerminal != snapshot.id) {
      _notifiedTerminal = snapshot.id;
      onTerminal?.call();
    }
    _syncKeepAlive();
  }

  Future<void> restore() async {
    if (_disposed || !repository.supportsChatRuns || _starting) return;
    final epoch = ++_epoch;
    _timer?.cancel();
    _restoring = true;
    _notify();
    try {
      final snapshot = await repository.getLatestChatRun(conversationId);
      if (!_current(epoch)) return;
      if (snapshot != null &&
          DismissedRunsStore.instance.isDismissed(snapshot.id)) {
        _acceptSnapshot(null, replace: true);
      } else {
        _acceptSnapshot(snapshot, replace: true);
      }
      _connectionError = null;
    } catch (_) {
      if (_current(epoch)) {
        _connectionError = appNotice(
          'l6CouldNotLoadGenerationStatusReconnect2eabb',
        );
      }
    } finally {
      if (_current(epoch)) {
        _restoring = false;
        _notify();
        _schedule();
      }
    }
  }

  Future<void> start(String inputMessageId) async {
    if (_disposed || _starting || _stopping || !repository.supportsChatRuns) {
      return;
    }
    if (_run != null && chatRunIsActive(_run!.status) && _pendingKey == null) {
      return;
    }
    if (_pendingInputId != null && _pendingInputId != inputMessageId) return;
    final epoch = ++_epoch;
    _timer?.cancel();
    _restoring = false;
    _starting = true;
    _pendingInputId = inputMessageId;
    _pendingKey ??=
        'chat-${DateTime.now().microsecondsSinceEpoch}-${Random.secure().nextInt(1 << 32)}';
    _connectionError = null;
    _notify();
    try {
      final snapshot = await repository.startChatRun(
        conversationId,
        inputMessageId,
        _pendingKey!,
      );
      if (!_current(epoch)) return;
      if (snapshot.inputMessageId != inputMessageId) {
        throw StateError('wrong input');
      }
      _acceptSnapshot(snapshot, replace: true);
      _pendingInputId = null;
      _pendingKey = null;
    } catch (_) {
      if (_current(epoch)) {
        // The request may have committed. Retain its exact key for re-delivery.
        _connectionError = appNotice(
          'l6TheStartResultIsUnconfirmedReconnecting3cc5d',
        );
      }
    } finally {
      if (_current(epoch)) {
        _starting = false;
        _notify();
        _schedule();
      }
    }
  }

  Future<void> reconnect() =>
      _pendingInputId == null ? restore() : start(_pendingInputId!);

  Future<void> retry() async {
    final view = state;
    if (view.canRetry) await start(view.run!.inputMessageId);
  }

  /// 取消当前生成并立即清除状态条展示。
  void dismiss() {
    final runId = _run?.id;
    if (runId != null) {
      DismissedRunsStore.instance.dismissRun(runId);
    }
    _timer?.cancel();
    _epoch++;
    _run = null;
    _draft = '';
    _draftSequence = 0;
    _tools.clear();
    _connectionError = null;
    _pendingInputId = null;
    _pendingKey = null;
    _restoring = false;
    _starting = false;
    _stopping = false;
    _polling = false;
    _historyResynced = false;
    _syncKeepAlive();
    _notify();
  }

  /// 若仍在生成则取消，随后清理状态条。
  Future<void> dismissOrCancel() async {
    final run = _run;
    if (run != null && chatRunIsActive(run.status)) {
      try {
        await stop();
      } catch (_) {}
    }
    dismiss();
  }

  Future<void> stop() async {
    final run = _run;
    if (_disposed || _stopping || run == null || !chatRunIsActive(run.status)) {
      return;
    }
    final epoch = _epoch;
    _stopping = true;
    _notify();
    try {
      final snapshot = await repository.cancelChatRun(conversationId, run.id);
      if (!_current(epoch)) return;
      _acceptSnapshot(snapshot);
      _connectionError = null;
    } catch (_) {
      if (_current(epoch)) {
        _connectionError = appNotice(
          'l6TheStopRequestIsUnconfirmedReconnectdaf8d',
        );
      }
    } finally {
      if (_current(epoch)) {
        _stopping = false;
        _notify();
        _schedule();
      }
    }
  }

  void _schedule() {
    _timer?.cancel();
    if (_disposed || _pendingKey != null) return;
    if (_connectionError != null ||
        (_run != null &&
            (chatRunIsActive(_run!.status) || _cursor < _run!.sequence))) {
      _timer = Timer(pollInterval, poll);
    }
  }

  /// At most one page and one snapshot per tick; no overlapping polls or
  /// unbounded catch-up loop for a slow consumer.
  Future<void> poll() async {
    if (_disposed || _starting || _restoring) return;
    if (_polling) {
      _schedule();
      return;
    }
    final run = _run;
    if (run == null) return;
    final epoch = _epoch;
    _polling = true;
    try {
      final page = await repository.listChatRunEvents(
        conversationId,
        run.id,
        _cursor,
        limit: 64,
      );
      if (!_current(epoch)) return;
      if (page.runId != run.id) throw StateError('wrong run');
      var needsSnapshot = false;
      var gap = false;
      for (final event in page.events) {
        if (event.runId != run.id) throw StateError('wrong event run');
        if (event.sequence <= _cursor) continue;
        if (event.sequence != _cursor + 1) {
          needsSnapshot = true;
          gap = true;
          _historyResynced = true;
          break;
        }
        _applyEvent(event);
        _cursor = event.sequence;
        if (const {
          'completed',
          'failed',
          'cancelled',
          'interrupted',
        }.contains(event.kind)) {
          needsSnapshot = true;
        }
      }
      if (page.nextSequence != _cursor && !gap) {
        needsSnapshot = true;
        gap = true;
        _historyResynced = true;
      }
      // Periodic snapshots also discover terminal state when its event is lost.
      if (needsSnapshot || ++_ticks % 4 == 0 || page.events.isEmpty) {
        final snapshot = await repository.getChatRun(conversationId, run.id);
        if (!_current(epoch)) return;
        _acceptSnapshot(snapshot);
        if (snapshot != null &&
            (gap ||
                (!chatRunIsActive(snapshot.status) &&
                    page.events.isEmpty &&
                    _cursor < snapshot.sequence))) {
          _cursor = snapshot.sequence;
          _historyResynced = true;
        }
      }
      _connectionError = null;
    } catch (_) {
      if (_current(epoch)) {
        _connectionError = appNotice(
          'l6GenerationStatusIsTemporarilyUnavailableSaved71c5d',
        );
        try {
          final snapshot = await repository.getChatRun(conversationId, run.id);
          if (!_current(epoch)) return;
          _acceptSnapshot(snapshot);
          _cursor = snapshot?.sequence ?? 0;
          _historyResynced = true;
          _connectionError = null;
        } catch (_) {
          // Keep the last authoritative state. A connection failure is not a
          // failed generation and never enables automatic write-tool replay.
        }
      }
    } finally {
      _polling = false;
      if (_current(epoch)) {
        _notify();
        _schedule();
      }
    }
  }

  void _applyEvent(ChatRunEventDto event) {
    final payload = jsonDecode(event.payloadJson);
    if (payload is! Map<String, dynamic>) throw StateError('invalid event');
    final active = _run != null && chatRunIsActive(_run!.status);
    if (active && event.sequence > _draftSequence) {
      if (event.kind == 'draft_reset') _draft = '';
      if (event.kind == 'text_delta' && payload['text'] is String) {
        _draft += payload['text'] as String;
      }
      if (event.kind == 'phase' && payload['phase'] is String) {
        _phase = payload['phase'] as String;
      }
      if (event.kind == 'request_started') _phase = 'requesting';
      if (event.kind == 'cancelling') _phase = 'cancelling';
      _draftSequence = event.sequence;
    }
    if (event.kind == 'tool_started' ||
        event.kind == 'tool_result' ||
        event.kind == 'tool_uncertain') {
      final id = payload['call_id'];
      final name = payload['name'];
      if (id is! String || name is! String) return;
      final outcome = event.kind == 'tool_started'
          ? 'running'
          : payload['outcome'] as String? ?? 'unknown';
      _tools[id] = ChatToolProgress(
        id,
        name,
        outcome,
        toolProgressDetails(name, outcome, payload['content']),
        content: payload['content'],
      );
      while (_tools.length > 20) {
        _tools.remove(_tools.keys.first);
      }
      if (outcome == 'proposal_ready') onProposal?.call();
    }
    if (event.kind == 'proposal_ready') onProposal?.call();
  }

  @override
  void dispose() {
    _disposed = true;
    _epoch++;
    _timer?.cancel();
    SyncKeepAlive.release('chat-run-$conversationId');
    super.dispose();
  }
}

final wikiChatMessagesProvider = FutureProvider.autoDispose
    .family<List<Message>, String>((ref, id) {
      final bridge =
          ref.read(storageRepositoryProvider) as RustBridgeRepository;
      return bridge.listMessages(id);
    });

/// 目标专属会话（goal_mentor）的消息流；与 wiki 页内聊天同构，
/// 但由 [GoalChatPanel] 消费。goal 会话不进主对话流，
/// 所以单独建 family，终态时与 wikiChatMessagesProvider 一起失效。
final goalChatMessagesProvider = FutureProvider.autoDispose
    .family<List<Message>, String>((ref, id) {
      final bridge =
          ref.read(storageRepositoryProvider) as RustBridgeRepository;
      return bridge.listMessages(id);
    });

final chatRunControllerProvider = Provider.autoDispose
    .family<ChatRunController, String>((ref, id) {
      final repository = ref.watch(conversationRepositoryProvider);
      final controller = ChatRunController(
        repository,
        id,
        onTerminal: () {
          ref.invalidate(chatBackgroundTasksProvider);
          ref.invalidate(messagesProvider);
          ref.invalidate(wikiChatMessagesProvider(id));
          ref.invalidate(goalChatMessagesProvider(id));
          ref.invalidate(conversationsProvider);
          ref.invalidate(pendingActionsProvider);
          ref.invalidate(wikiPagesProvider);
          ref.invalidate(wikiPageProvider);
          ref.invalidate(wikiDerivativesProvider);
          ref.invalidate(pageRelationsProvider);
          ref.invalidate(todosProvider);
          ref.invalidate(activeAiProviderProvider);
          ref.invalidate(todayTokenUsageProvider);
        },
        onProposal: () => ref.invalidate(pendingActionsProvider),
      );
      void queuedRunStarted() {
        if (repository.chatQueueRunStarted.value?.conversationId == id) {
          unawaited(controller.restore());
        }
      }

      repository.chatQueueRunStarted.addListener(queuedRunStarted);
      ref.onDispose(() {
        repository.chatQueueRunStarted.removeListener(queuedRunStarted);
        controller.dispose();
      });
      Future.microtask(controller.restore);
      return controller;
    });

final chatRunStateProvider = StreamProvider.autoDispose
    .family<ChatRunView, String>((ref, id) {
      final controller = ref.watch(chatRunControllerProvider(id));
      return Stream<ChatRunView>.multi((sink) {
        void changed() => sink.add(controller.state);
        controller.addListener(changed);
        changed();
        sink.onCancel = () => controller.removeListener(changed);
      });
    });
