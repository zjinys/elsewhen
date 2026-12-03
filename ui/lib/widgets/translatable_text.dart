import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../l10n/localization.dart';
import '../providers/text_translation_provider.dart';

class TranslatableText extends ConsumerStatefulWidget {
  const TranslatableText(this.text, {super.key, this.targetLocale, this.style});

  final String text;
  final String? targetLocale;
  final TextStyle? style;

  @override
  ConsumerState<TranslatableText> createState() => _TranslatableTextState();
}

class _TranslatableTextState extends ConsumerState<TranslatableText> {
  String? _locale;
  String? _translation;
  String? _error;
  bool _loading = false;
  bool _showTranslation = false;
  int _request = 0;

  void _reset() {
    _request++;
    _translation = null;
    _error = null;
    _loading = false;
    _showTranslation = false;
  }

  String _targetLocale() =>
      widget.targetLocale ?? Localizations.localeOf(context).toLanguageTag();

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final locale = _targetLocale();
    if (_locale != locale) {
      _locale = locale;
      _reset();
    }
  }

  @override
  void didUpdateWidget(covariant TranslatableText oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.text != widget.text ||
        oldWidget.targetLocale != widget.targetLocale) {
      _locale = _targetLocale();
      _reset();
    }
  }

  Future<void> _translate() async {
    if (_loading) return;
    if (_translation != null) {
      setState(() => _showTranslation = !_showTranslation);
      return;
    }
    final request = ++_request;
    setState(() {
      _loading = true;
      _error = null;
    });
    try {
      final translated = await ref.read(textTranslationProvider)(
        text: widget.text,
        targetLocale: _locale!,
      );
      if (!mounted || request != _request) return;
      if (translated.trim().isEmpty) throw StateError('translation_empty');
      setState(() {
        _translation = translated;
        _showTranslation = true;
        _loading = false;
      });
    } catch (error) {
      if (!mounted || request != _request) return;
      setState(() {
        _loading = false;
        _error = context.errorMessage(context.l10n.textTranslate, error);
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final label = _loading
        ? context.l10n.textTranslating
        : _error != null
        ? context.l10n.retry
        : _showTranslation
        ? context.l10n.textShowOriginal
        : _translation != null
        ? context.l10n.textShowTranslation
        : context.l10n.textTranslate;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        SelectableText(
          _showTranslation ? _translation! : widget.text,
          style: widget.style,
        ),
        if (widget.text.trim().isNotEmpty || _showTranslation)
          Padding(
            padding: const EdgeInsets.only(top: 6),
            child: Wrap(
              spacing: 8,
              runSpacing: 4,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                if (widget.text.trim().isNotEmpty)
                  TextButton.icon(
                    onPressed: _loading ? null : _translate,
                    icon: _loading
                        ? const SizedBox.square(
                            dimension: 14,
                            child: CircularProgressIndicator(strokeWidth: 2),
                          )
                        : const Icon(Icons.translate, size: 15),
                    label: Text(label),
                    style: TextButton.styleFrom(
                      visualDensity: VisualDensity.compact,
                      padding: const EdgeInsets.symmetric(
                        horizontal: 8,
                        vertical: 4,
                      ),
                    ),
                  ),
                if (_showTranslation)
                  Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 7,
                      vertical: 2,
                    ),
                    decoration: BoxDecoration(
                      color: Theme.of(context)
                          .colorScheme
                          .surfaceContainerHighest,
                      borderRadius: BorderRadius.circular(6),
                      border: Border.all(
                        color: Theme.of(context).colorScheme.outlineVariant
                            .withValues(alpha: 0.7),
                        width: 0.5,
                      ),
                    ),
                    child: Text(
                      context.l10n.textMachineTranslation,
                      style: Theme.of(context).textTheme.labelSmall?.copyWith(
                        fontSize: 11,
                        color: Theme.of(context).colorScheme.onSurfaceVariant,
                      ),
                    ),
                  ),
              ],
            ),
          ),
        if (_error != null)
          Text(
            _error!,
            style: TextStyle(color: Theme.of(context).colorScheme.error),
          ),
      ],
    );
  }
}
