import 'dart:async';
import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../bridge/rust_bridge_repository.dart';
import '../l10n/localization.dart';
import '../theme/app_theme.dart';
import '../theme/content_font.dart';
import '../theme/design_tokens.dart';
import '../utils/pretty_time.dart';

class PersonalMemoryScreen extends ConsumerStatefulWidget {
  final bool embedded;
  const PersonalMemoryScreen({super.key, this.embedded = false});

  @override
  ConsumerState<PersonalMemoryScreen> createState() =>
      _PersonalMemoryScreenState();
}

class _PersonalMemoryScreenState extends ConsumerState<PersonalMemoryScreen> {
  Map<String, dynamic>? _document;
  Object? _error;
  bool _busy = false;
  bool _loading = false;
  Timer? _poll;

  RustBridgeRepository get _repo =>
      ref.read(storageRepositoryProvider) as RustBridgeRepository;

  @override
  void initState() {
    super.initState();
    _load();
    _poll = Timer.periodic(const Duration(seconds: 10), (_) {
      if (!_busy && !_loading) _load();
    });
  }

  @override
  void dispose() {
    _poll?.cancel();
    super.dispose();
  }

  Future<void> _load() async {
    if (_loading) return;
    _loading = true;
    try {
      final document = Map<String, dynamic>.from(
        jsonDecode(await _repo.getPersonalMemory()) as Map,
      );
      if (mounted) {
        setState(() {
          _document = document;
          _error = null;
        });
      }
    } catch (error) {
      if (mounted) setState(() => _error = error);
    } finally {
      _loading = false;
    }
  }

  Future<void> _edit() async {
    final document = _document!;
    final dark = Theme.of(context).brightness == Brightness.dark;
    setState(() => _busy = true);
    var edited = document['text'] as String;
    final content = await showDialog<String>(
      context: context,
      builder: (context) => AlertDialog(
        backgroundColor: AppTheme.surface1,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(16),
          side: DesignTokens.hairlineSide(dark),
        ),
        title: Row(
          children: [
            Icon(
              Icons.edit_note_outlined,
              size: 20,
              color: AppTheme.accentPrimary,
            ),
            const SizedBox(width: AppTheme.space2),
            Text(
              context.l10n.narrativeMemoryEdit,
              style: TextStyle(
                fontSize: TypographyTokens.title,
                fontWeight: FontWeight.w600,
                color: AppTheme.textPrimary,
              ),
            ),
          ],
        ),
        content: SizedBox(
          width: 560,
          child: TextFormField(
            initialValue: edited,
            onChanged: (value) => edited = value,
            minLines: 6,
            maxLines: 16,
            maxLength: 6000,
            style: TextStyle(
              fontSize: TypographyTokens.body,
              height: 1.6,
              color: AppTheme.textPrimary,
            ),
            decoration: InputDecoration(
              filled: true,
              fillColor: AppTheme.surface2.withValues(alpha: dark ? 0.65 : 0.8),
              border: OutlineInputBorder(
                borderRadius: BorderRadius.circular(12),
                borderSide: DesignTokens.hairlineSide(dark),
              ),
              enabledBorder: OutlineInputBorder(
                borderRadius: BorderRadius.circular(12),
                borderSide: DesignTokens.hairlineSide(dark),
              ),
              focusedBorder: OutlineInputBorder(
                borderRadius: BorderRadius.circular(12),
                borderSide: BorderSide(
                  color: AppTheme.accentPrimary,
                  width: 1.2,
                ),
              ),
              contentPadding: const EdgeInsets.all(14),
              helperText: context.l10n.narrativeMemoryProtected,
              helperStyle: TextStyle(
                fontSize: TypographyTokens.secondary,
                color: AppTheme.textSecondary,
              ),
              helperMaxLines: 3,
            ),
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context),
            child: Text(context.l10n.cancel),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, edited),
            child: Text(context.l10n.save),
          ),
        ],
      ),
    );
    if (!mounted) return;
    try {
      if (content != null) {
        await _repo.editPersonalMemory(document['revision'] as String, content);
        await _load();
      }
    } catch (error) {
      if (mounted) setState(() => _error = error);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _forget(String id) async {
    setState(() => _busy = true);
    try {
      await _repo.forgetPersonalMemory(_document!['revision'] as String, id);
      await _load();
    } catch (error) {
      if (mounted) setState(() => _error = error);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _restore(String id) async {
    setState(() => _busy = true);
    try {
      await _repo.restorePersonalMemory(_document!['revision'] as String, id);
      await _load();
    } catch (error) {
      if (mounted) setState(() => _error = error);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final dark = Theme.of(context).brightness == Brightness.dark;
    final document = _document;
    final paragraphs = (document?['paragraphs'] as List? ?? []).cast<Map>();
    final forgotten = (document?['forgotten'] as List? ?? []).cast<Map>();
    final updatedAt = document?['updated_at'] as String?;
    final updatedLabel = prettyTimestamp(updatedAt, strings: context.l10n);

    final content = ListView(
      padding: const EdgeInsets.all(AppTheme.space6),
      children: [
        _MemoryCardContainer(
          dark: dark,
          padding: const EdgeInsets.all(22),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Container(
                    padding: const EdgeInsets.all(8),
                    decoration: BoxDecoration(
                      color: AppTheme.accentPrimary.withValues(alpha: 0.12),
                      borderRadius: BorderRadius.circular(8),
                    ),
                    child: Icon(
                      Icons.psychology_outlined,
                      color: AppTheme.accentPrimary,
                      size: 20,
                    ),
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          context.l10n.memoryManager,
                          style: TextStyle(
                            fontSize: TypographyTokens.title,
                            fontWeight: FontWeight.w600,
                            color: AppTheme.textPrimary,
                            letterSpacing: -0.2,
                          ),
                        ),
                        if (updatedLabel != null) ...[
                          const SizedBox(height: 2),
                          Text(
                            updatedLabel,
                            style: TextStyle(
                              fontSize: TypographyTokens.micro,
                              color: AppTheme.textTertiary,
                            ),
                          ),
                        ],
                      ],
                    ),
                  ),
                  if (document != null)
                    OutlinedButton.icon(
                      onPressed: _busy ? null : _edit,
                      icon: const Icon(
                        Icons.edit_outlined,
                        size: DesignTokens.iconMicro,
                      ),
                      label: Text(context.l10n.edit),
                      style: OutlinedButton.styleFrom(
                        foregroundColor: AppTheme.textPrimary,
                        side: BorderSide(color: AppTheme.boundaryColor),
                        padding: const EdgeInsets.symmetric(
                          horizontal: 14,
                          vertical: 10,
                        ),
                        shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(10),
                        ),
                      ),
                    ),
                ],
              ),
              const SizedBox(height: 14),
              Container(
                width: double.infinity,
                padding: const EdgeInsets.symmetric(
                  horizontal: 14,
                  vertical: 10,
                ),
                decoration: BoxDecoration(
                  color: AppTheme.surface2.withValues(alpha: dark ? 0.45 : 0.7),
                  borderRadius: BorderRadius.circular(10),
                  border: DesignTokens.hairlineBorder(dark),
                ),
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Padding(
                      padding: const EdgeInsets.only(top: 2),
                      child: Icon(
                        Icons.info_outline,
                        size: 15,
                        color: AppTheme.textTertiary,
                      ),
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        context.l10n.narrativeMemoryHelp,
                        style: TextStyle(
                          fontSize: TypographyTokens.secondary,
                          height: 1.55,
                          color: AppTheme.textSecondary,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(height: 18),
              if (_error != null) ...[
                _MemoryErrorNotice(error: _error!),
                const SizedBox(height: 14),
              ],
              if (document == null && _error == null)
                const Padding(
                  padding: EdgeInsets.symmetric(vertical: 40),
                  child: Center(
                    child: CircularProgressIndicator(strokeWidth: 2),
                  ),
                ),
              if (document != null && paragraphs.isEmpty)
                _MemoryEmptyState(dark: dark),
              if (paragraphs.isNotEmpty)
                ContentFontScope(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      for (var i = 0; i < paragraphs.length; i++) ...[
                        if (i > 0) const SizedBox(height: 12),
                        _MemoryParagraphCard(
                          dark: dark,
                          paragraph: paragraphs[i],
                          busy: _busy,
                          onForget: () =>
                              _forget(paragraphs[i]['id'] as String),
                        ),
                      ],
                    ],
                  ),
                ),
            ],
          ),
        ),
        if (forgotten.isNotEmpty) ...[
          const SizedBox(height: AppTheme.space4),
          _MemoryExpansionCard(
            dark: dark,
            icon: Icons.visibility_off_outlined,
            title: context.l10n.narrativeMemoryForgotten,
            count: forgotten.length,
            children: [
              for (var i = 0; i < forgotten.length; i++) ...[
                if (i > 0) const SizedBox(height: 10),
                _ForgottenParagraphRow(
                  dark: dark,
                  text: forgotten[i]['text'] as String,
                  busy: _busy,
                  onRestore: () => _restore(forgotten[i]['id'] as String),
                ),
              ],
            ],
          ),
        ],
        if (document != null && paragraphs.isNotEmpty) ...[
          const SizedBox(height: AppTheme.space4),
          _MemoryExpansionCard(
            dark: dark,
            icon: Icons.source_outlined,
            title: context.l10n.narrativeMemorySources,
            children: [
              Text(
                context.l10n.narrativeMemoryCoverage,
                style: TextStyle(
                  fontSize: TypographyTokens.secondary,
                  height: 1.55,
                  color: AppTheme.textSecondary,
                ),
              ),
              if ((updatedAt ?? '').isNotEmpty) ...[
                const SizedBox(height: 6),
                Text(
                  updatedLabel == null || updatedLabel == updatedAt
                      ? updatedAt!
                      : '$updatedLabel · $updatedAt',
                  style: TextStyle(
                    fontSize: TypographyTokens.micro,
                    color: AppTheme.textTertiary,
                  ),
                ),
              ],
              const SizedBox(height: 12),
              _SourcesList(dark: dark, paragraphs: paragraphs),
            ],
          ),
        ],
      ],
    );

    return widget.embedded
        ? content
        : Scaffold(
            backgroundColor: AppTheme.surface0,
            body: SafeArea(child: content),
          );
  }
}

class _MemoryCardContainer extends StatelessWidget {
  const _MemoryCardContainer({
    required this.dark,
    required this.child,
    this.padding = EdgeInsets.zero,
  });

  final bool dark;
  final Widget child;
  final EdgeInsetsGeometry padding;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: padding,
      decoration: BoxDecoration(
        color: AppTheme.surface1.withValues(alpha: dark ? 0.78 : 0.94),
        borderRadius: BorderRadius.circular(16),
        border: Border.all(color: AppTheme.surface3.withValues(alpha: 0.6)),
        boxShadow: ShadowTokens.level1(dark),
      ),
      child: Material(type: MaterialType.transparency, child: child),
    );
  }
}

class _MemoryParagraphCard extends StatelessWidget {
  const _MemoryParagraphCard({
    required this.dark,
    required this.paragraph,
    required this.busy,
    required this.onForget,
  });

  final bool dark;
  final Map paragraph;
  final bool busy;
  final VoidCallback onForget;

  @override
  Widget build(BuildContext context) {
    final text = paragraph['text'] as String;
    final manual = paragraph['manual'] == true;
    final sources = (paragraph['sources'] as List? ?? const []).cast<Map>();
    final lifetime = paragraph['lifetime'] as Map?;
    final expiresAt = lifetime?['kind'] == 'temporary'
        ? prettyTimestamp(
            lifetime?['expires_at'] as String?,
            strings: context.l10n,
          )
        : null;

    return Container(
      padding: const EdgeInsets.fromLTRB(16, 14, 14, 10),
      decoration: BoxDecoration(
        color: AppTheme.surface2.withValues(alpha: dark ? 0.55 : 0.85),
        borderRadius: BorderRadius.circular(12),
        border: DesignTokens.hairlineBorder(dark),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SelectableText(
            text,
            style: TextStyle(
              fontSize: TypographyTokens.body,
              height: 1.7,
              color: AppTheme.textPrimary,
            ),
          ),
          const SizedBox(height: 10),
          Row(
            children: [
              Expanded(
                child: Wrap(
                  spacing: 8,
                  runSpacing: 4,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    if (manual)
                      _MetaPill(
                        icon: Icons.shield_outlined,
                        label: context.l10n.narrativeMemoryManual,
                        color: AppTheme.accentPrimary,
                      ),
                    if (!manual && expiresAt != null)
                      _MetaPill(
                        icon: Icons.schedule_outlined,
                        label: expiresAt,
                        color: AppTheme.textTertiary,
                      ),
                    if (!manual && sources.isNotEmpty)
                      _MetaPill(
                        icon: Icons.format_quote_rounded,
                        label: '${sources.length}',
                        color: AppTheme.textTertiary,
                      ),
                  ],
                ),
              ),
              TextButton.icon(
                onPressed: busy ? null : onForget,
                icon: const Icon(
                  Icons.visibility_off_outlined,
                  size: DesignTokens.iconMicro,
                ),
                label: Text(
                  context.l10n.narrativeMemoryForget,
                  style: const TextStyle(fontSize: TypographyTokens.secondary),
                ),
                style: TextButton.styleFrom(
                  foregroundColor: AppTheme.textTertiary,
                  padding: const EdgeInsets.symmetric(
                    horizontal: 10,
                    vertical: 6,
                  ),
                  minimumSize: Size.zero,
                  tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                  shape: RoundedRectangleBorder(
                    borderRadius: BorderRadius.circular(8),
                  ),
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

class _MetaPill extends StatelessWidget {
  const _MetaPill({
    required this.icon,
    required this.label,
    required this.color,
  });

  final IconData icon;
  final String label;
  final Color color;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
      decoration: BoxDecoration(
        color: color.withValues(alpha: 0.1),
        borderRadius: BorderRadius.circular(999),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(icon, size: 12, color: color),
          const SizedBox(width: 4),
          Text(
            label,
            style: TextStyle(
              fontSize: TypographyTokens.micro,
              fontWeight: FontWeight.w500,
              color: color,
            ),
          ),
        ],
      ),
    );
  }
}

class _MemoryEmptyState extends StatelessWidget {
  const _MemoryEmptyState({required this.dark});

  final bool dark;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 28),
      decoration: BoxDecoration(
        color: AppTheme.surface2.withValues(alpha: dark ? 0.35 : 0.6),
        borderRadius: BorderRadius.circular(12),
        border: DesignTokens.hairlineBorder(dark),
      ),
      child: Column(
        children: [
          Icon(
            Icons.psychology_outlined,
            size: 32,
            color: AppTheme.textTertiary,
          ),
          const SizedBox(height: 10),
          Text(
            context.l10n.narrativeMemoryEmpty,
            textAlign: TextAlign.center,
            style: TextStyle(
              fontSize: TypographyTokens.body,
              height: 1.6,
              color: AppTheme.textSecondary,
            ),
          ),
        ],
      ),
    );
  }
}

class _MemoryErrorNotice extends StatelessWidget {
  const _MemoryErrorNotice({required this.error});

  final Object error;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
      decoration: BoxDecoration(
        color: AppTheme.error.withValues(alpha: 0.1),
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: AppTheme.error.withValues(alpha: 0.35)),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Icon(Icons.error_outline, size: 16, color: AppTheme.error),
          const SizedBox(width: 8),
          Expanded(
            child: Text(
              error.toString(),
              style: TextStyle(
                fontSize: TypographyTokens.secondary,
                color: AppTheme.error,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _MemoryExpansionCard extends StatelessWidget {
  const _MemoryExpansionCard({
    required this.dark,
    required this.icon,
    required this.title,
    required this.children,
    this.count,
  });

  final bool dark;
  final IconData icon;
  final String title;
  final List<Widget> children;
  final int? count;

  @override
  Widget build(BuildContext context) {
    return _MemoryCardContainer(
      dark: dark,
      child: Theme(
        data: Theme.of(context).copyWith(dividerColor: Colors.transparent),
        child: ExpansionTile(
          tilePadding: const EdgeInsets.symmetric(horizontal: 20, vertical: 4),
          childrenPadding: const EdgeInsets.fromLTRB(20, 0, 20, 18),
          shape: const Border(),
          collapsedShape: const Border(),
          iconColor: AppTheme.textSecondary,
          collapsedIconColor: AppTheme.textTertiary,
          title: Row(
            children: [
              Icon(icon, size: DesignTokens.icon, color: AppTheme.textSecondary),
              const SizedBox(width: 10),
              Text(
                title,
                style: TextStyle(
                  fontSize: TypographyTokens.body,
                  fontWeight: FontWeight.w600,
                  color: AppTheme.textPrimary,
                ),
              ),
              if (count != null) ...[
                const SizedBox(width: 8),
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 8,
                    vertical: 2,
                  ),
                  decoration: BoxDecoration(
                    color: AppTheme.surface3,
                    borderRadius: BorderRadius.circular(999),
                  ),
                  child: Text(
                    '$count',
                    style: TextStyle(
                      fontSize: TypographyTokens.micro,
                      color: AppTheme.textSecondary,
                    ),
                  ),
                ),
              ],
            ],
          ),
          expandedCrossAxisAlignment: CrossAxisAlignment.stretch,
          children: children,
        ),
      ),
    );
  }
}

class _ForgottenParagraphRow extends StatelessWidget {
  const _ForgottenParagraphRow({
    required this.dark,
    required this.text,
    required this.busy,
    required this.onRestore,
  });

  final bool dark;
  final String text;
  final bool busy;
  final VoidCallback onRestore;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.fromLTRB(14, 12, 12, 12),
      decoration: BoxDecoration(
        color: AppTheme.surface2.withValues(alpha: dark ? 0.45 : 0.75),
        borderRadius: BorderRadius.circular(10),
        border: DesignTokens.hairlineBorder(dark),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Expanded(
            child: Text(
              text,
              style: TextStyle(
                fontSize: TypographyTokens.body,
                height: 1.55,
                color: AppTheme.textSecondary,
              ),
            ),
          ),
          const SizedBox(width: 12),
          OutlinedButton(
            onPressed: busy ? null : onRestore,
            style: OutlinedButton.styleFrom(
              foregroundColor: AppTheme.accentPrimary,
              side: BorderSide(
                color: AppTheme.accentPrimary.withValues(alpha: 0.4),
              ),
              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
              minimumSize: Size.zero,
              tapTargetSize: MaterialTapTargetSize.shrinkWrap,
              shape: RoundedRectangleBorder(
                borderRadius: BorderRadius.circular(8),
              ),
            ),
            child: Text(
              context.l10n.narrativeMemoryRestore,
              style: const TextStyle(fontSize: TypographyTokens.secondary),
            ),
          ),
        ],
      ),
    );
  }
}

class _SourcesList extends StatelessWidget {
  const _SourcesList({required this.dark, required this.paragraphs});

  final bool dark;
  final List<Map> paragraphs;

  @override
  Widget build(BuildContext context) {
    final items = <Widget>[];
    for (final paragraph in paragraphs) {
      if (paragraph['manual'] == true) {
        items.add(
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
            decoration: BoxDecoration(
              color: AppTheme.surface2.withValues(alpha: dark ? 0.4 : 0.7),
              borderRadius: BorderRadius.circular(10),
              border: DesignTokens.hairlineBorder(dark),
            ),
            child: Row(
              children: [
                Icon(
                  Icons.edit_note_outlined,
                  size: 16,
                  color: AppTheme.accentPrimary,
                ),
                const SizedBox(width: 8),
                Text(
                  context.l10n.narrativeMemoryManual,
                  style: TextStyle(
                    fontSize: TypographyTokens.secondary,
                    color: AppTheme.textPrimary,
                  ),
                ),
              ],
            ),
          ),
        );
        continue;
      }
      for (final source in (paragraph['sources'] as List? ?? const []).cast<Map>()) {
        items.add(
          Container(
            padding: const EdgeInsets.fromLTRB(12, 10, 12, 10),
            decoration: BoxDecoration(
              color: AppTheme.surface2.withValues(alpha: dark ? 0.4 : 0.7),
              borderRadius: BorderRadius.circular(10),
              border: Border(
                left: BorderSide(
                  color: AppTheme.accentPrimary.withValues(alpha: 0.6),
                  width: 2.5,
                ),
              ),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                SelectableText(
                  source['quote'] as String,
                  style: TextStyle(
                    fontSize: TypographyTokens.secondary,
                    height: 1.55,
                    color: AppTheme.textPrimary,
                  ),
                ),
                const SizedBox(height: 4),
                Text(
                  source['id'] as String,
                  style: TextStyle(
                    fontSize: TypographyTokens.micro,
                    color: AppTheme.textTertiary,
                  ),
                ),
              ],
            ),
          ),
        );
      }
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (var i = 0; i < items.length; i++) ...[
          if (i > 0) const SizedBox(height: 8),
          items[i],
        ],
      ],
    );
  }
}
