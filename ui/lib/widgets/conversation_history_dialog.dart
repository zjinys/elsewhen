import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../bridge/rust_bridge_repository.dart';
import '../l10n/localization.dart';

void showConversationHistory(BuildContext context, String target, String url) {
  final uri = Uri.tryParse(url);
  final parts = uri?.path.split('/') ?? [];
  final version = uri?.queryParameters['version'];
  if (uri?.scheme != 'history' ||
      parts.length != 2 ||
      version == null ||
      version.isEmpty) {
    return;
  }
  showDialog<void>(
    context: context,
    builder: (_) => _HistoryDialog(
      target: target,
      conversation: parts[0],
      message: parts[1],
      version: version,
    ),
  );
}

class _HistoryDialog extends ConsumerStatefulWidget {
  const _HistoryDialog({
    required this.target,
    required this.conversation,
    required this.message,
    required this.version,
  });
  final String target, conversation, message, version;
  @override
  ConsumerState<_HistoryDialog> createState() => _HistoryDialogState();
}

class _HistoryDialogState extends ConsumerState<_HistoryDialog> {
  late Future<String> _future;
  @override
  void initState() {
    super.initState();
    _load(0);
  }

  void _load(int offset) {
    final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
    _future = repo.readEpisodicHistory(
      widget.target,
      widget.conversation,
      widget.message,
      widget.version,
      offset,
    );
  }

  @override
  Widget build(BuildContext context) => AlertDialog(
    title: Text(context.l10n.historyOriginalTitle),
    content: SizedBox(
      width: 640,
      child: FutureBuilder<String>(
        future: _future,
        builder: (context, snapshot) {
          if (snapshot.hasError) {
            return Text(context.l10n.historyOriginalUnavailable);
          }
          if (!snapshot.hasData) {
            return const SizedBox(
              height: 80,
              child: Center(child: CircularProgressIndicator()),
            );
          }
          final data = jsonDecode(snapshot.data!) as Map;
          final messages = data['messages'] as List? ?? [];
          return SingleChildScrollView(
            child: SelectionArea(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(context.l10n.historyOriginalHelp),
                  Text(
                    '${(data['current_state'] as Map?)?['conversation_title'] ?? ''}',
                  ),
                  for (final m in messages) ...[
                    const Divider(),
                    Text(
                      '${m['role'] == 'user' ? context.l10n.historyOriginalUser : context.l10n.historyOriginalAssistant} · ${m['recorded_at']}',
                    ),
                    Text(m['excerpt'] as String? ?? ''),
                    if (m['message_id'] == widget.message &&
                        m['next_start_char'] is int)
                      TextButton(
                        onPressed: () =>
                            setState(() => _load(m['next_start_char'] as int)),
                        child: Text(context.l10n.historyOriginalMore),
                      ),
                  ],
                ],
              ),
            ),
          );
        },
      ),
    ),
    actions: [
      TextButton(
        onPressed: () => Navigator.of(context).pop(),
        child: Text(context.l10n.close),
      ),
    ],
  );
}
