import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../bridge/api.dart';
import '../bridge/rust_bridge_repository.dart';
import 'conversation_provider.dart';
import 'wiki_provider.dart';

/// Independent of the current conversation's chat-run controller. Polling
/// observes user work only and never starts or retries a maintenance job.
final chatBackgroundTasksProvider =
    StreamProvider.autoDispose<List<ChatBackgroundTaskDto>>((ref) {
      final bridge =
          ref.watch(storageRepositoryProvider) as RustBridgeRepository;
      if (!bridge.supportsChatBackgroundTasks) return Stream.value(const []);
      return Stream.multi((sink) {
        Timer? timer;
        var disposed = false;
        var loading = false;
        final delivered = <String>{};
        final pages = <String>{};
        Future<void> poll() async {
          if (disposed || loading) return;
          loading = true;
          try {
            final tasks = await bridge.listChatBackgroundTasks();
            if (disposed) return;
            for (final task in tasks) {
              if (task.resultPageSlug != null &&
                  pages.add(task.resultPageSlug!)) {
                ref.invalidate(wikiPagesProvider);
                ref.invalidate(wikiPageProvider(task.resultPageSlug!));
              }
              if (task.resultMessageId != null &&
                  delivered.add(task.resultMessageId!)) {
                ref.invalidate(messagesProvider);
                ref.invalidate(conversationsProvider);
              }
            }
            sink.add(tasks);
          } catch (error, stack) {
            if (!disposed) sink.addError(error, stack);
          } finally {
            loading = false;
          }
        }

        unawaited(poll());
        timer = Timer.periodic(
          const Duration(seconds: 3),
          (_) => unawaited(poll()),
        );
        sink.onCancel = () {
          disposed = true;
          timer?.cancel();
        };
      });
    });
