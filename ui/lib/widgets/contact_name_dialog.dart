import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../bridge/rust_bridge_repository.dart';
import '../models/wiki_page.dart';
import '../l10n/localization.dart';
import 'app_error_notice.dart';

class ContactNameDialog extends ConsumerStatefulWidget {
  const ContactNameDialog({super.key, required this.page});
  final WikiPage page;

  @override
  ConsumerState<ContactNameDialog> createState() => _ContactNameDialogState();
}

class _ContactNameDialogState extends ConsumerState<ContactNameDialog> {
  late final _name = TextEditingController(text: widget.page.title);
  bool _saving = false;
  Object? _error;

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  Future<void> _save() async {
    final title = _name.text.trim();
    if (_saving || title.isEmpty) return;
    setState(() {
      _saving = true;
      _error = null;
    });
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      final page = await repo.renameContactPage(widget.page, title);
      if (mounted) Navigator.pop(context, page);
    } catch (e) {
      if (mounted) {
        setState(() {
          _saving = false;
          _error = e;
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) => PopScope(
    canPop: !_saving,
    child: AlertDialog(
      title: Text(context.l10n.contactRename),
      content: SizedBox(
        width: 360,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            TextField(
              controller: _name,
              autofocus: true,
              enabled: !_saving,
              maxLength: 200,
              decoration: InputDecoration(labelText: context.l10n.contactName),
              onChanged: (_) => setState(() {}),
              onSubmitted: (_) => _save(),
            ),
            if (_error != null)
              AppErrorMessage(action: context.l10n.save, error: _error!),
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: _saving ? null : () => Navigator.pop(context),
          child: Text(context.l10n.cancel),
        ),
        FilledButton(
          onPressed: _saving || _name.text.trim().isEmpty ? null : _save,
          child: Text(context.l10n.save),
        ),
      ],
    ),
  );
}
