import 'dart:convert';
import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../bridge/rust_bridge_repository.dart';
import '../models/todo.dart';
import '../l10n/localization.dart';
import '../providers/wiki_provider.dart';
import 'app_error_notice.dart';
import '../providers/knowledge_provider.dart';
import 'knowledge_panel.dart';

Future<void> showTaskResults(BuildContext context, Todo todo) =>
    showDialog<void>(
      context: context,
      barrierDismissible: false,
      builder: (_) => _TaskResultsDialog(todo: todo),
    );

class _TaskResultsDialog extends ConsumerStatefulWidget {
  const _TaskResultsDialog({required this.todo});
  final Todo todo;
  @override
  ConsumerState<_TaskResultsDialog> createState() => _TaskResultsDialogState();
}

class _TaskResultsDialogState extends ConsumerState<_TaskResultsDialog> {
  final _text = TextEditingController();
  String _key =
      UniqueKey().toString() + DateTime.now().microsecondsSinceEpoch.toString();
  String? _corrects;
  String? _submittedPayload;
  Timer? _poll;
  bool _saving = false;
  bool _failed = false;
  List<dynamic>? _results;
  RustBridgeRepository get _repo =>
      ref.read(storageRepositoryProvider) as RustBridgeRepository;

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void dispose() {
    _poll?.cancel();
    _text.dispose();
    super.dispose();
  }

  Future<void> _load() async {
    try {
      final result = jsonDecode(await _repo.getTodoResults(widget.todo.id));
      if (mounted) {
        setState(() {
          _results = result['results'] as List<dynamic>;
          _failed = false;
        });
        _poll?.cancel();
        if (_results!.any(
          (row) => ['pending', 'running', 'retry'].contains(row['status']),
        )) {
          _poll = Timer(const Duration(seconds: 3), _load);
        }
      }
    } catch (error) {
      if (mounted) setState(() => _failed = true);
    }
  }

  Future<void> _save() async {
    if (_saving || _text.text.trim().isEmpty) return;
    final payload = jsonEncode([_text.text, _corrects]);
    if (_submittedPayload != null && _submittedPayload != payload) {
      _key =
          UniqueKey().toString() +
          DateTime.now().microsecondsSinceEpoch.toString();
    }
    _submittedPayload = payload;
    setState(() => _saving = true);
    try {
      await _repo.recordTodoResult(
        widget.todo.id,
        _text.text,
        _key,
        correctsEventId: _corrects,
      );
      if (!mounted) return;
      _text.clear();
      _corrects = null;
      _submittedPayload = null;
      _key =
          UniqueKey().toString() +
          DateTime.now().microsecondsSinceEpoch.toString();
      await _load();
    } catch (error) {
      if (mounted) showAppError(context, context.l10n.save, error);
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  Future<void> _review(String id) async {
    try {
      final proposals = await ref.read(knowledgeRepositoryProvider).proposals();
      if (!mounted) return;
      final selected = proposals.where((p) => p.id == id).firstOrNull;
      if (selected == null) {
        await _load();
        return;
      }
      await showDialog<void>(
        context: context,
        builder: (context) => AlertDialog(
          content: SizedBox(
            width: 720,
            child: SingleChildScrollView(
              child: KnowledgeProposalCard(proposal: selected),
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
      await _load();
    } catch (error) {
      if (mounted) showAppError(context, context.l10n.load, error);
    }
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    return PopScope(
      canPop: !_saving && _text.text.trim().isEmpty,
      child: AlertDialog(
        title: Text('${l10n.taskResults} · ${widget.todo.title}'),
        content: SizedBox(
          width: 600,
          child: SingleChildScrollView(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(l10n.taskResultReported),
                if (_corrects != null) Text(l10n.taskResultCorrection),
                const SizedBox(height: 12),
                TextField(
                  controller: _text,
                  enabled: !_saving,
                  onChanged: (_) => setState(() {}),
                  minLines: 3,
                  maxLines: 8,
                  decoration: InputDecoration(hintText: l10n.taskResultHint),
                ),
                const SizedBox(height: 12),
                if (_failed)
                  TextButton(onPressed: _load, child: Text(l10n.retry)),
                if (_results == null && !_failed)
                  const LinearProgressIndicator(),
                for (final row in _results ?? []) ...[
                  const Divider(),
                  SelectableText(row['text'] as String),
                  if (row['corrected'] == true)
                    Text(l10n.taskResultCorrected)
                  else
                    TextButton(
                      onPressed: _saving
                          ? null
                          : () => setState(() {
                              _corrects = row['event_id'] as String;
                              _text.text = row['text'] as String;
                            }),
                      child: Text(l10n.taskResultCorrect),
                    ),
                  Text('${row['created_at']} · ${l10n.taskResultSaved}'),
                  Text(switch (row['status']) {
                    'pending' || 'running' || 'retry' => l10n.taskResultPending,
                    'failed' => l10n.taskResultFailed,
                    _ =>
                      (row['pages'] as List).isNotEmpty ||
                              (row['proposals'] as List).isNotEmpty
                          ? l10n.taskResultOrganized
                          : l10n.taskResultNoOutput,
                  }),
                  for (final proposal in row['proposals'] as List<dynamic>)
                    TextButton(
                      onPressed: () => _review(proposal['id'] as String),
                      child: Text(
                        '${l10n.taskResultReview}: ${proposal['title']}',
                      ),
                    ),
                  for (final page in row['pages'] as List<dynamic>)
                    TextButton(
                      child: Text(page['title'] as String),
                      onPressed: () async {
                        try {
                          final target = await _repo.getWikiPage(
                            page['slug'] as String,
                          );
                          if (!context.mounted || target == null) return;
                          openWikiPageTab(ref, target);
                          Navigator.of(context).pop();
                        } catch (error) {
                          if (context.mounted) {
                            showAppError(context, l10n.open, error);
                          }
                        }
                      },
                    ),
                ],
              ],
            ),
          ),
        ),
        actions: [
          TextButton(
            onPressed: _saving
                ? null
                : () async {
                    if (_text.text.trim().isNotEmpty) {
                      final discard = await showDialog<bool>(
                        context: context,
                        builder: (dialogContext) => AlertDialog(
                          content: Text(l10n.taskResultDiscard),
                          actions: [
                            TextButton(
                              onPressed: () =>
                                  Navigator.pop(dialogContext, false),
                              child: Text(l10n.cancel),
                            ),
                            TextButton(
                              onPressed: () =>
                                  Navigator.pop(dialogContext, true),
                              child: Text(l10n.close),
                            ),
                          ],
                        ),
                      );
                      if (discard != true || !context.mounted) return;
                      setState(() => _text.clear());
                      await Future<void>.delayed(Duration.zero);
                    }
                    if (context.mounted) Navigator.of(context).pop();
                  },
            child: Text(l10n.close),
          ),
          FilledButton(
            onPressed: _saving ? null : _save,
            child: Text(l10n.save),
          ),
        ],
      ),
    );
  }
}
