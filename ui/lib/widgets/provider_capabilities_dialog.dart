import 'package:material_ui/material_ui.dart';

import '../bridge/api.dart' as api;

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

  bool get _chinese => Localizations.localeOf(context).languageCode == 'zh';
  String _text(String chinese, String english) => _chinese ? chinese : english;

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
        _text('限额必须是正整数', 'Limits must be positive integers'),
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
        throw StateError(_text('请重新打开渠道设置', 'Reopen provider settings'));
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
    title: Text(_text('渠道能力与请求诊断', 'Provider capabilities and requests')),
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
              _text(
                '仅填写已从渠道或文档核实的物理限额；留空表示未知。记录绑定当前渠道和模型，过期后不再使用。保存表示你已核对下方依据。',
                'Enter only limits verified with the provider or its documentation. Blank means unknown. Records apply to this endpoint and model until expiry. Saving confirms that you checked the reference.',
              ),
            ),
            const SizedBox(height: 16),
            if (!_loaded && _error == null) const LinearProgressIndicator(),
            if (_loaded) ...[
              _field(_window, _text('总窗口（token）', 'Context window (tokens)')),
              _field(_input, _text('独立输入上限（token）', 'Input limit (tokens)')),
              _field(_output, _text('独立输出上限（token）', 'Output limit (tokens)')),
              DropdownButtonFormField<String>(
                initialValue: _source,
                decoration: InputDecoration(labelText: _text('依据来源', 'Source')),
                items: [
                  DropdownMenuItem(
                    value: 'verified_documentation',
                    child: Text(_text('已核实文档', 'Verified documentation')),
                  ),
                  DropdownMenuItem(
                    value: 'provider_reported',
                    child: Text(_text('渠道明确报告', 'Reported by provider')),
                  ),
                ],
                onChanged: _saving
                    ? null
                    : (value) => setState(() => _source = value!),
              ),
              const SizedBox(height: 12),
              _field(
                _reference,
                _text('文档或渠道报告依据', 'Documentation or provider reference'),
              ),
              _field(
                _expires,
                _text('有效期截止（ISO 8601）', 'Valid until (ISO 8601)'),
              ),
              DropdownButtonFormField<String>(
                initialValue: _reasoning?.toString() ?? 'unknown',
                decoration: InputDecoration(
                  labelText: _text(
                    '输出上限包含推理 token',
                    'Output limit includes reasoning tokens',
                  ),
                ),
                items: [
                  DropdownMenuItem(
                    value: 'unknown',
                    child: Text(_text('未知', 'Unknown')),
                  ),
                  DropdownMenuItem(
                    value: 'true',
                    child: Text(_text('是', 'Yes')),
                  ),
                  DropdownMenuItem(
                    value: 'false',
                    child: Text(_text('否', 'No')),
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
                _text(
                  '最近请求（只读，最多 100 个）',
                  'Recent requests (read only, up to 100)',
                ),
              ),
              if (_requests.isEmpty)
                Text(_text('尚无请求诊断', 'No request diagnostics yet')),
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
        child: Text(_text('关闭', 'Close')),
      ),
      TextButton(
        onPressed: _loaded && !_saving ? () => _save(clear: true) : null,
        child: Text(_text('清除能力记录', 'Clear capability record')),
      ),
      FilledButton(
        onPressed: _loaded && !_saving ? _save : null,
        child: Text(_text('保存已核实能力', 'Save verified capabilities')),
      ),
    ],
  );
}
