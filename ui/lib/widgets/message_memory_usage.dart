import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../bridge/rust_bridge_repository.dart';
import '../l10n/localization.dart';

/// A read-only view of recorded request selection; it never reloads source
/// bodies or grants memory access to a model.
class MessageMemoryUsage extends ConsumerWidget {
  const MessageMemoryUsage({
    super.key,
    required this.conversationId,
    required this.messageId,
  });
  final String conversationId;
  final String messageId;

  @override
  Widget build(BuildContext context, WidgetRef ref) => IconButton(
    tooltip: context.l10n.memoryUsageTitle,
    icon: const Icon(Icons.data_usage_outlined, size: 13),
    visualDensity: VisualDensity.compact,
    padding: EdgeInsets.zero,
    constraints: const BoxConstraints(minWidth: 24, minHeight: 20),
    onPressed: () {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final future = repo.getMessageMemoryUsage(conversationId, messageId);
      showDialog<void>(
        context: context,
        builder: (context) => AlertDialog(
          title: Text(context.l10n.memoryUsageTitle),
          content: SizedBox(
            width: 600,
            child: FutureBuilder<String>(
              future: future,
              builder: (context, snapshot) {
                if (snapshot.hasError) {
                  return SelectableText('${snapshot.error}');
                }
                if (!snapshot.hasData) {
                  return const SizedBox(
                    height: 70,
                    child: Center(child: CircularProgressIndicator()),
                  );
                }
                final data = jsonDecode(snapshot.data!) as Map;
                final attempts = data['attempts'] as List? ?? [];
                if (data['recorded'] != true) {
                  return Text(context.l10n.memoryUsageUnavailable);
                }
                return SingleChildScrollView(
                  child: SelectionArea(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Text(context.l10n.memoryUsageHelp),
                        if (data['truncated'] == true)
                          Text(context.l10n.memoryUsageTruncated),
                        for (final attempt in attempts) ...[
                          const Divider(),
                          Text(
                            '${attempt['model']} · ${attempt['attempt']} · ${_transport(context, attempt['transport'])}',
                          ),
                          for (final row in attempt['segments'] as List? ?? [])
                            Padding(
                              padding: const EdgeInsets.symmetric(vertical: 3),
                              child: Text(
                                '${row['segment']['purpose']} · ${row['selection'] == 'included' ? context.l10n.memoryUsageIncluded : context.l10n.memoryUsageOmitted}'
                                '${row['omission_reason'] == null ? '' : ' (${row['omission_reason']})'}\n'
                                '${row['segment']['identity_hash'] ?? ''}\n${row['segment']['version']}',
                                style: Theme.of(context).textTheme.bodySmall,
                              ),
                            ),
                          for (final memory
                              in attempt['narrative_memory'] as List? ?? [])
                            Text(
                              '${context.l10n.narrativeMemoryRevision}: ${memory['revision']}\n${context.l10n.narrativeMemoryParagraphs}: ${(memory['paragraph_ids'] as List).join(', ')}',
                              style: Theme.of(context).textTheme.bodySmall,
                            ),
                          for (final omission
                              in attempt['preliminary_omissions'] as List? ??
                                  [])
                            Text(
                              '${omission['purpose']} · ${context.l10n.memoryUsageOmitted} · ${omission['messages']} (${omission['reason']})',
                              style: Theme.of(context).textTheme.bodySmall,
                            ),
                          if ((attempt['unlisted_segments'] as int? ?? 0) > 0)
                            Text(context.l10n.memoryUsageTruncated),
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
              onPressed: () => Navigator.pop(context),
              child: Text(context.l10n.close),
            ),
          ],
        ),
      );
    },
  );

  String _transport(BuildContext context, dynamic state) => switch (state) {
    'response_received' => context.l10n.memoryUsageResponse,
    'not_sent' => context.l10n.memoryUsageNotSent,
    _ => context.l10n.memoryUsageUnknown,
  };
}
