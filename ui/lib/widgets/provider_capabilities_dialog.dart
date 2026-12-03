import 'package:material_ui/material_ui.dart';

import '../bridge/api.dart' as api;
import '../l10n/localization.dart';

class ProviderCapabilitiesDialog extends StatefulWidget {
  const ProviderCapabilitiesDialog({super.key, required this.provider});

  final api.AiProviderConfigDto provider;

  @override
  State<ProviderCapabilitiesDialog> createState() =>
      _ProviderCapabilitiesDialogState();
}

class _ProviderCapabilitiesDialogState
    extends State<ProviderCapabilitiesDialog> {
  final _window = TextEditingController();
  final _input = TextEditingController();
  final _output = TextEditingController();
  final _reference = TextEditingController();
  final _expires = TextEditingController();
  String _source = 'verified_documentation';
  bool? _reasoning;
  bool _loaded = false;
  bool _saving = false;
  String? _error;
  List<api.ProviderRequestDiagnosticDto> _requests = [];

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    try {
      final record = await api.getProviderCapabilities(
        providerId: widget.provider.id,
      );
      final requests = await api.listProviderRequestDiagnostics(
        providerId: widget.provider.id,
      );
      if (!mounted) return;
      _window.text = record?.contextWindow?.toString() ?? '';
      _input.text = record?.inputLimit?.toString() ?? '';
      _output.text = record?.outputLimit?.toString() ?? '';
      _reference.text = record?.reference ?? '';
      _expires.text =
          record?.expiresAt ??
          DateTime.now()
              .toUtc()
              .add(const Duration(days: 30))
              .toIso8601String();
      setState(() {
        _source = record?.source ?? 'verified_documentation';
        _reasoning = record?.reasoningInOutput;
        _requests = requests;
        _loaded = true;
      });
    } catch (error) {
      if (mounted) setState(() => _error = error.toString());
    }
  }

  int? _number(TextEditingController controller) {
    final text = controller.text.trim();
    if (text.isEmpty) return null;
    final value = int.tryParse(text);
    if (value == null || value <= 0) {
      throw FormatException(
        context.l10n.providerCapabilitiesLimitsMustBePositiveIntegers,
      );
    }
    return value;
  }

  Future<void> _save({bool clear = false}) async {
    setState(() {
      _saving = true;
      _error = null;
    });
    try {
      final token = widget.provider.revisionToken;
      if (token == null) {
        throw StateError(
          context.l10n.providerCapabilitiesReopenProviderSettings,
        );
      }
      await api.saveProviderCapabilities(
        providerId: widget.provider.id,
        revisionToken: token,
        capabilities: clear
            ? null
            : api.ProviderCapabilitiesDto(
                contextWindow: _number(_window),
                inputLimit: _number(_input),
                outputLimit: _number(_output),
                reasoningInOutput: _reasoning,
                source: _source,
                reference: _reference.text.trim(),
                verifiedAt: DateTime.now().toUtc().toIso8601String(),
                expiresAt: DateTime.parse(_expires.text.trim())
                    .toUtc()
                    .toIso8601String(),
              ),
      );
      if (mounted) Navigator.of(context).pop(true);
    } catch (error) {
      if (mounted) {
        setState(() {
          _saving = false;
          _error = error.toString();
        });
      }
    }
  }

  @override
  void dispose() {
    for (final controller in [_window, _input, _output, _reference, _expires]) {
      controller.dispose();
    }
    super.dispose();
  }

  Widget _field(TextEditingController controller, String label) => Padding(
    padding: const EdgeInsets.only(bottom: 12),
    child: TextField(
      controller: controller,
      enabled: !_saving,
      decoration: InputDecoration(labelText: label),
    ),
  );

  @override
  Widget build(BuildContext context) => AlertDialog(
    title: Text(
      context.l10n.providerCapabilitiesProviderCapabilitiesAndRequests,
    ),
    content: SizedBox(
      width: 620,
      child: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text('${widget.provider.name} · ${widget.provider.model}'),
            const SizedBox(height: 12),
            Text(
              context
                  .l10n
                  .providerCapabilitiesEnterOnlyLimitsVerifiedWithTheProviderOr,
            ),
            const SizedBox(height: 16),
            if (!_loaded && _error == null) const LinearProgressIndicator(),
            if (_loaded) ...[
              _field(
                _window,
                context.l10n.providerCapabilitiesContextWindowTokens,
              ),
              _field(_input, context.l10n.providerCapabilitiesInputLimitTokens),
              _field(
                _output,
                context.l10n.providerCapabilitiesOutputLimitTokens,
              ),
              DropdownButtonFormField<String>(
                initialValue: _source,
                decoration: InputDecoration(
                  labelText: context.l10n.providerCapabilitiesSource,
                ),
                items: [
                  DropdownMenuItem(
                    value: 'verified_documentation',
                    child: Text(
                      context.l10n.providerCapabilitiesVerifiedDocumentation,
                    ),
                  ),
                  DropdownMenuItem(
                    value: 'provider_reported',
                    child: Text(
                      context.l10n.providerCapabilitiesReportedByProvider,
                    ),
                  ),
                ],
                onChanged: _saving
                    ? null
                    : (value) => setState(() => _source = value!),
              ),
              const SizedBox(height: 12),
              _field(
                _reference,
                context
                    .l10n
                    .providerCapabilitiesDocumentationOrProviderReference,
              ),
              _field(
                _expires,
                context.l10n.providerCapabilitiesValidUntilISO8601,
              ),
              DropdownButtonFormField<String>(
                initialValue: _reasoning?.toString() ?? 'unknown',
                decoration: InputDecoration(
                  labelText: context
                      .l10n
                      .providerCapabilitiesOutputLimitIncludesReasoningTokens,
                ),
                items: [
                  DropdownMenuItem(
                    value: 'unknown',
                    child: Text(context.l10n.l6Unknownd9c32),
                  ),
                  DropdownMenuItem(
                    value: 'true',
                    child: Text(context.l10n.providerCapabilitiesYes),
                  ),
                  DropdownMenuItem(
                    value: 'false',
                    child: Text(context.l10n.providerCapabilitiesNo),
                  ),
                ],
                onChanged: _saving
                    ? null
                    : (value) => setState(
                        () => _reasoning = value == 'unknown'
                            ? null
                            : value == 'true',
                      ),
              ),
              const SizedBox(height: 20),
              Text(
                context.l10n.providerCapabilitiesRecentRequestsReadOnlyUpTo100,
              ),
              if (_requests.isEmpty)
                Text(context.l10n.providerCapabilitiesNoRequestDiagnosticsYet),
              for (final request in _requests)
                ExpansionTile(
                  title: Text(
                    '${request.model} · ${request.attemptStatus ?? request.status} · ${request.attempt ?? "—"}',
                  ),
                  subtitle: Text(
                    '${request.trigger ?? "—"}${request.errorKind == null ? "" : " · ${request.errorKind}"}',
                  ),
                  children: [
                    SelectableText(
                      '${request.executionId}\n${request.requestId}\n${request.budgetJson ?? ""}\n${request.usageJson ?? ""}',
                    ),
                  ],
                ),
            ],
            if (_error != null)
              Padding(
                padding: const EdgeInsets.only(top: 12),
                child: SelectableText(
                  _error!,
                  style: TextStyle(color: Theme.of(context).colorScheme.error),
                ),
              ),
          ],
        ),
      ),
    ),
    actions: [
      TextButton(
        onPressed: _saving ? null : () => Navigator.of(context).pop(),
        child: Text(context.l10n.close),
      ),
      TextButton(
        onPressed: _loaded && !_saving ? () => _save(clear: true) : null,
        child: Text(context.l10n.providerCapabilitiesClearCapabilityRecord),
      ),
      FilledButton(
        onPressed: _loaded && !_saving ? _save : null,
        child: Text(context.l10n.providerCapabilitiesSaveVerifiedCapabilities),
      ),
    ],
  );
}
