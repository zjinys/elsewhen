import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../l10n/localization.dart';
import '../providers/text_translation_provider.dart';
import '../theme/app_theme.dart';
import '../theme/content_font.dart';
import '../theme/design_tokens.dart';
import 'app_error_notice.dart';
import 'markdown_view.dart';

/// Bilingual reader backed by persisted, source-bound translation artifacts.
class WikiTranslationView extends ConsumerStatefulWidget {
  const WikiTranslationView({
    super.key,
    required this.markdown,
    required this.child,
    this.editing = false,
    this.onTapWikiPage,
    this.layoutBuilder,
    this.onCompareChanged,
  });

  final String markdown;
  final Widget child;
  final bool editing;
  final void Function(String slug)? onTapWikiPage;
  final Widget Function(Widget toolbar, Widget content)? layoutBuilder;
  final ValueChanged<bool>? onCompareChanged;

  @override
  ConsumerState<WikiTranslationView> createState() =>
      _WikiTranslationViewState();
}

class _WikiTranslationViewState extends ConsumerState<WikiTranslationView> {
  String? _target;
  String? _translation;
  Object? _error;
  bool _loading = false;
  bool _compare = false;
  int _request = 0;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _target ??= Localizations.localeOf(context).languageCode == 'zh'
        ? 'zh-Hans'
        : 'en';
  }

  void _setCompare(bool value) {
    if (_compare == value) return;
    _compare = value;
    widget.onCompareChanged?.call(value);
  }

  void _reset() {
    _request++;
    _translation = null;
    _error = null;
    _loading = false;
    _compare = false;
  }

  @override
  void didUpdateWidget(covariant WikiTranslationView oldWidget) {
    super.didUpdateWidget(oldWidget);
    final wasComparing = _compare;
    if (oldWidget.markdown != widget.markdown) _reset();
    if (widget.editing) _compare = false;
    if (wasComparing && !_compare) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) widget.onCompareChanged?.call(false);
      });
    }
  }

  Future<void> _translate() async {
    if (_loading) return;
    if (_translation != null) {
      setState(() => _setCompare(!_compare));
      return;
    }
    final request = ++_request;
    setState(() {
      _loading = true;
      _error = null;
    });
    try {
      final result = await ref.read(textTranslationProvider)(
        text: widget.markdown,
        targetLocale: _target!,
      );
      if (!mounted || request != _request) return;
      if (result.trim().isEmpty) throw StateError('translation_output_empty');
      setState(() {
        _translation = result;
        _loading = false;
        _setCompare(!widget.editing);
      });
    } catch (error) {
      if (!mounted || request != _request) return;
      setState(() {
        _loading = false;
        _error = error;
      });
    }
  }

  Widget _column(String label, String markdown) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      Padding(
        padding: const EdgeInsets.only(bottom: AppTheme.space4),
        child: Text(
          label,
          style: TextStyle(
            fontSize: TypographyTokens.secondary,
            fontWeight: FontWeight.w600,
            color: AppTheme.textSecondary,
          ),
        ),
      ),
      MarkdownView(markdown: markdown, onTapWikiPage: widget.onTapWikiPage),
    ],
  );

  @override
  Widget build(BuildContext context) {
    if (widget.editing || widget.markdown.trim().isEmpty) {
      return widget.layoutBuilder?.call(
            const SizedBox.shrink(),
            widget.child,
          ) ??
          widget.child;
    }
    final l10n = context.l10n;
    final dark = Theme.of(context).brightness == Brightness.dark;
    final targetLabel = _target == 'en' ? l10n.english : l10n.chinese;
    final content = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (widget.layoutBuilder == null)
          Padding(
            padding: const EdgeInsets.symmetric(
              horizontal: AppTheme.space4,
              vertical: 6,
            ),
            child: Wrap(
              spacing: AppTheme.space3,
              runSpacing: AppTheme.space2,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 10,
                    vertical: 4,
                  ),
                  decoration: BoxDecoration(
                    color: AppTheme.surface2,
                    borderRadius: BorderRadius.circular(8),
                    border: DesignTokens.hairlineBorder(dark),
                  ),
                  child: DropdownButtonHideUnderline(
                    child: DropdownButton<String>(
                      value: _target,
                      isDense: true,
                      dropdownColor: AppTheme.surface2,
                      style: TextStyle(
                        fontSize: TypographyTokens.secondary,
                        color: AppTheme.textPrimary,
                      ),
                      iconSize: DesignTokens.icon,
                      items: [
                        DropdownMenuItem(
                          value: 'zh-Hans',
                          child: Text(l10n.wikiTranslateChinese),
                        ),
                        DropdownMenuItem(
                          value: 'en',
                          child: Text(l10n.wikiTranslateEnglish),
                        ),
                      ],
                      onChanged: (value) {
                        if (value == null || value == _target) return;
                        setState(() {
                          _target = value;
                          _reset();
                        });
                      },
                    ),
                  ),
                ),
                TextButton.icon(
                  onPressed: _loading ? null : _translate,
                  icon: _loading
                      ? const SizedBox.square(
                          dimension: DesignTokens.iconMicro,
                          child: CircularProgressIndicator(strokeWidth: 2),
                        )
                      : const Icon(Icons.translate, size: DesignTokens.icon),
                  label: Text(
                    _loading
                        ? l10n.textTranslating
                        : _error != null
                        ? l10n.retry
                        : _compare
                        ? l10n.textShowOriginal
                        : l10n.wikiTranslateCompare,
                  ),
                ),
                if (_compare)
                  Text(
                    l10n.textMachineTranslation,
                    style: TextStyle(
                      fontSize: TypographyTokens.secondary,
                      color: AppTheme.textTertiary,
                    ),
                  ),
              ],
            ),
          ),
        if (_error != null)
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: AppTheme.space4),
            child: AppErrorMessage(
              action: l10n.textTranslate,
              error: _error!,
              style: TextStyle(
                fontSize: TypographyTokens.secondary,
                color: AppTheme.error,
              ),
            ),
          ),
        Expanded(
          child: !_compare
              ? widget.child
              : LayoutBuilder(
                  builder: (context, constraints) => SingleChildScrollView(
                    padding: const EdgeInsets.all(AppTheme.space6),
                    child: ContentFontScope(
                      child: SelectionArea(
                        child: constraints.maxWidth >= 720
                            ? Row(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Expanded(
                                    child: _column(
                                      l10n.wikiTranslateOriginal,
                                      widget.markdown,
                                    ),
                                  ),
                                  const SizedBox(width: AppTheme.space8),
                                  Expanded(
                                    child: _column(
                                      '${l10n.textMachineTranslation} · $targetLabel',
                                      _translation!,
                                    ),
                                  ),
                                ],
                              )
                            : Column(
                                crossAxisAlignment: CrossAxisAlignment.stretch,
                                children: [
                                  _column(
                                    l10n.wikiTranslateOriginal,
                                    widget.markdown,
                                  ),
                                  const Divider(height: 40),
                                  _column(
                                    '${l10n.textMachineTranslation} · $targetLabel',
                                    _translation!,
                                  ),
                                ],
                              ),
                      ),
                    ),
                  ),
                ),
        ),
      ],
    );
    if (widget.layoutBuilder == null) return content;
    final toolbar = PopupMenuButton<String>(
      tooltip: _loading ? l10n.textTranslating : l10n.textTranslate,
      enabled: !_loading,
      icon: _loading
          ? const SizedBox.square(
              dimension: DesignTokens.icon,
              child: CircularProgressIndicator(strokeWidth: 2),
            )
          : Icon(
              Icons.translate,
              color: _compare ? AppTheme.accentPrimary : null,
            ),
      onSelected: (value) {
        if (value == 'original') {
          setState(() => _setCompare(false));
        } else {
          if (_target != value) {
            setState(() {
              _target = value;
              _reset();
            });
            widget.onCompareChanged?.call(false);
          }
          _translate();
        }
      },
      itemBuilder: (context) => [
        if (_compare)
          PopupMenuItem(value: 'original', child: Text(l10n.textShowOriginal)),
        PopupMenuItem(value: 'zh-Hans', child: Text(l10n.wikiTranslateChinese)),
        PopupMenuItem(value: 'en', child: Text(l10n.wikiTranslateEnglish)),
        if (_error != null)
          PopupMenuItem(value: _target, child: Text(l10n.retry)),
      ],
    );
    return widget.layoutBuilder!(toolbar, content);
  }
}
