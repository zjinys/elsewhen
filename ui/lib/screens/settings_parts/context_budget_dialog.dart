part of '../settings_screen.dart';

class _ContextBudgetDialog extends StatefulWidget {
  const _ContextBudgetDialog();

  @override
  State<_ContextBudgetDialog> createState() => _ContextBudgetDialogState();
}

class _ContextBudgetDialogState extends State<_ContextBudgetDialog> {
  final _trigger = TextEditingController();
  final _history = TextEditingController();
  final _tools = TextEditingController();
  bool _loading = true;
  bool _saving = false;
  String? _error;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    try {
      final settings = await api.getContextBudgetPreferences();
      if (!mounted) return;
      _trigger.text = settings.triggerPercent?.toString() ?? '';
      _history.text = settings.historyTarget?.toString() ?? '';
      _tools.text = settings.toolResultLimit?.toString() ?? '';
      setState(() => _loading = false);
    } catch (error) {
      if (mounted) setState(() => _error = appFailure(error));
    }
  }

  int? _value(TextEditingController controller) =>
      controller.text.trim().isEmpty
      ? null
      : int.tryParse(controller.text.trim()) ?? 0;

  Future<void> _save() async {
    setState(() {
      _saving = true;
      _error = null;
    });
    try {
      await api.saveContextBudgetPreferences(
        preferences: api.ContextBudgetPreferencesDto(
          triggerPercent: _value(_trigger),
          historyTarget: _value(_history),
          toolResultLimit: _value(_tools),
        ),
      );
      if (mounted) Navigator.pop(context);
    } catch (error) {
      if (mounted) setState(() => _error = appFailure(error));
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  @override
  void dispose() {
    _trigger.dispose();
    _history.dispose();
    _tools.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => AlertDialog(
    title: Text(context.l10n.contextBudgetSettings),
    content: SizedBox(
      width: 440,
      child: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            if (_error != null) Text(_error!),
            if (_loading && _error == null) const CircularProgressIndicator(),
            if (!_loading) ...[
              Text(context.l10n.contextBudgetHelp),
              const SizedBox(height: 16),
              for (final field in [
                (context.l10n.contextBudgetTrigger, _trigger),
                (context.l10n.contextHistoryTarget, _history),
                (context.l10n.contextToolLimit, _tools),
              ]) ...[
                TextField(
                  controller: field.$2,
                  enabled: !_saving,
                  keyboardType: TextInputType.number,
                  decoration: InputDecoration(
                    labelText: field.$1,
                    hintText: context.l10n.optional,
                  ),
                ),
                const SizedBox(height: 12),
              ],
            ],
          ],
        ),
      ),
    ),
    actions: [
      TextButton(
        onPressed: _saving ? null : () => Navigator.pop(context),
        child: Text(context.l10n.cancel),
      ),
      FilledButton(
        onPressed: _loading || _saving ? null : _save,
        child: Text(context.l10n.save),
      ),
    ],
  );
}
