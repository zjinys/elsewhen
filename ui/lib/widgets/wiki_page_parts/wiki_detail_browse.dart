part of '../wiki_page_detail_view.dart';

//! 库浏览 tab 与沉浸内容容器。

class _WikiBrowseTab extends StatelessWidget {
  const _WikiBrowseTab();
  @override
  Widget build(BuildContext context) => const KnowledgeLibrary();
}

/// 阅读颜色面：统一亮色暖纸、护眼深灰与极黑三套主题的纸面、护目字色与边框（正常浏览与沉浸阅读共用）。
class _ReadingSurfacePalette {
  const _ReadingSurfacePalette({
    required this.backdrop,
    required this.paper,
    required this.hud,
    required this.border,
    required this.text,
  });

  final Color backdrop;
  final Color paper;
  final Color hud;
  final Color border;
  final Color text;

  static _ReadingSurfacePalette resolve(AppThemeVariant variant) {
    return switch (variant) {
      AppThemeVariant.light => _ReadingSurfacePalette(
        backdrop: const Color(0xFFF3EFE8),
        paper: const Color(0xFFFCFBF8),
        hud: const Color(0xFFF6F3EC),
        border: AppTheme.boundaryColor,
        text: AppTheme.textPrimary,
      ),
      AppThemeVariant.softDark => _ReadingSurfacePalette(
        backdrop: AppTheme.surface0,
        paper: AppTheme.surface1,
        hud: AppTheme.surface1,
        border: AppTheme.boundaryColor,
        // softDark 的 textPrimary (#D6D3CD) 已为暖米灰 ~10.6:1 无眩光，不再降灰。
        text: AppTheme.textPrimary,
      ),
      AppThemeVariant.dark => _ReadingSurfacePalette(
        backdrop: AppTheme.surface0,
        paper: AppTheme.surface1,
        hud: AppTheme.surface1,
        border: AppTheme.boundaryColor,
        text: Color.lerp(AppTheme.textPrimary, AppTheme.textSecondary, 0.45)!,
      ),
    };
  }
}

String _formatReadingSummary(AppLocalizations l10n, String markdown) {
  final chars = markdown.replaceAll(RegExp(r'\s+'), '').length;
  final cjk = RegExp(r'[\u4e00-\u9fff]').allMatches(markdown).length;
  final latinWords = RegExp(r'[A-Za-z0-9]+').allMatches(markdown).length;
  final rawMinutes = cjk / 400.0 + latinWords / 220.0;
  final minutes = rawMinutes < 0.75 ? 0 : rawMinutes.round().clamp(1, 999);
  final duration = minutes < 1
      ? l10n.wikiLessThanOneMinute
      : l10n.wikiReadingMinutes(minutes);
  return '${l10n.wikiStatsExactChars('$chars')} · $duration';
}

class _ReadingEndFooter extends StatelessWidget {
  const _ReadingEndFooter({
    required this.padding,
    required this.borderColor,
  });

  final EdgeInsets padding;
  final Color borderColor;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: padding,
      child: Column(
        children: [
          Container(
            height: 1,
            width: 72,
            color: borderColor.withValues(alpha: 0.55),
          ),
          const SizedBox(height: 14),
          Text(
            '— ${context.l10n.wikiEndOfArticle} —',
            style: TextStyle(
              fontSize: TypographyTokens.micro,
              letterSpacing: 1.2,
              color: AppTheme.textTertiary,
            ),
          ),
        ],
      ),
    );
  }
}

class _ImmersiveHeading {
  const _ImmersiveHeading({
    required this.nodeIndex,
    required this.level,
    required this.title,
  });

  final int nodeIndex;
  final int level;
  final String title;
}

List<_ImmersiveHeading> _extractImmersiveHeadings(EditorState state) {
  final children = state.document.root.children;
  final result = <_ImmersiveHeading>[];
  for (var i = 0; i < children.length; i++) {
    final node = children[i];
    if (node.type != HeadingBlockKeys.type) continue;
    final level = (node.attributes[HeadingBlockKeys.level] as int?) ?? 1;
    if (level < 1 || level > 3) continue;
    final title = node.delta?.toPlainText().trim() ?? '';
    if (title.isEmpty) continue;
    result.add(_ImmersiveHeading(nodeIndex: i, level: level, title: title));
  }
  return result;
}

/// 沉浸阅读视图：专注长文阅读器布局（顶部 HUD + 进度条 + 可折叠目录大纲 + 暖纸阅读面 + 舒展排版）。
class _ImmersiveReaderView extends ConsumerStatefulWidget {
  const _ImmersiveReaderView({
    required this.page,
    required this.onExit,
    required this.onWikiLinkTap,
    required this.onSave,
    required this.onDirtyChanged,
    required this.chatOpen,
    required this.onOpenChat,
  });

  final WikiPage page;
  final VoidCallback onExit;
  final void Function(String slug) onWikiLinkTap;
  final Future<void> Function(String markdown) onSave;
  final void Function(bool dirty) onDirtyChanged;
  final bool chatOpen;
  final VoidCallback onOpenChat;

  @override
  ConsumerState<_ImmersiveReaderView> createState() =>
      _ImmersiveReaderViewState();
}

class _ImmersiveReaderViewState extends ConsumerState<_ImmersiveReaderView> {
  final FocusNode _focusNode = FocusNode();
  EditorState? _editorState;
  EditorScrollController? _scrollController;
  List<_ImmersiveHeading> _headings = const [];
  double _progress = 0.0;
  bool _hasScrolled = false;
  int? _activeHeadingNodeIndex;
  bool _outlineOpen = false;
  bool _compare = false;
  double _viewportHeight = 640.0;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && !widget.chatOpen) {
        _focusNode.requestFocus();
      }
    });
  }

  @override
  void dispose() {
    _unbindScroll();
    _focusNode.dispose();
    super.dispose();
  }

  void _unbindScroll() {
    _scrollController?.itemPositionsListener.itemPositions.removeListener(
      _onPositionsChanged,
    );
  }

  void _handleEditorReady(
    EditorState editorState,
    EditorScrollController? scrollController,
  ) {
    if (!mounted) return;
    _unbindScroll();
    _editorState = editorState;
    _scrollController = scrollController;
    scrollController?.itemPositionsListener.itemPositions.addListener(
      _onPositionsChanged,
    );
    final headings = _extractImmersiveHeadings(editorState);
    setState(() {
      _headings = headings;
      if (headings.isEmpty) _outlineOpen = false;
      _activeHeadingNodeIndex = headings.isEmpty
          ? null
          : headings.first.nodeIndex;
    });
    _onPositionsChanged();
  }

  void _onPositionsChanged() {
    final controller = _scrollController;
    final editorState = _editorState;
    if (!mounted || controller == null || editorState == null) return;
    final positions = controller.itemPositionsListener.itemPositions.value;
    if (positions.isEmpty) return;

    final rootCount = editorState.document.root.children.length;
    // header 在 index 0，footer 在 index rootCount + 1
    final totalItems = rootCount + 2;
    final visible =
        positions
            .where((p) => p.itemTrailingEdge > 0 && p.itemLeadingEdge < 1)
            .toList()
          ..sort((a, b) => a.index.compareTo(b.index));
    if (visible.isEmpty) return;

    final first = visible.first;
    final last = visible.last;
    final firstSpan = math.max(
      0.01,
      first.itemTrailingEdge - first.itemLeadingEdge,
    );
    final passedInFirst = (-first.itemLeadingEdge).clamp(0.0, firstSpan) / firstSpan;
    final passedAbove = first.index + passedInFirst;

    final lastSpan = math.max(
      0.01,
      last.itemTrailingEdge - last.itemLeadingEdge,
    );
    final remainingInLast =
        (last.itemTrailingEdge - 1.0).clamp(0.0, lastSpan) / lastSpan;
    final remainingBelow = (totalItems - 1 - last.index) + remainingInLast;

    final total = passedAbove + remainingBelow;
    final nextProgress = total <= 0.001
        ? 1.0
        : (passedAbove / total).clamp(0.0, 1.0);
    final nextScrolled = first.index > 0 || first.itemLeadingEdge < -0.04;

    int? nextActiveHeading = _activeHeadingNodeIndex;
    if (_headings.isNotEmpty) {
      final anchorItem = visible.firstWhere(
        (p) => p.itemTrailingEdge >= 0.18,
        orElse: () => first,
      );
      final docAnchor = anchorItem.index - 1;
      nextActiveHeading = _headings.first.nodeIndex;
      for (final heading in _headings) {
        if (heading.nodeIndex <= docAnchor) {
          nextActiveHeading = heading.nodeIndex;
        } else {
          break;
        }
      }
    }

    if ((nextProgress - _progress).abs() >= 0.004 ||
        nextScrolled != _hasScrolled ||
        nextActiveHeading != _activeHeadingNodeIndex) {
      setState(() {
        _progress = nextProgress;
        _hasScrolled = nextScrolled;
        _activeHeadingNodeIndex = nextActiveHeading;
      });
    }
  }

  void _scrollToHeading(int nodeIndex, bool autoCloseOutline) {
    final controller = _scrollController;
    if (controller == null) return;
    // header 占 index 0，正文节点 index 顺延 +1
    controller.itemScrollController.scrollTo(
      index: nodeIndex + 1,
      alignment: 0.04,
      duration: const Duration(milliseconds: 260),
      curve: Curves.easeOutCubic,
    );
    setState(() {
      _activeHeadingNodeIndex = nodeIndex;
      if (autoCloseOutline) _outlineOpen = false;
    });
  }

  void _scrollToTop() {
    _scrollController?.itemScrollController.scrollTo(
      index: 0,
      duration: const Duration(milliseconds: 280),
      curve: Curves.easeOutCubic,
    );
  }

  void _scrollByOffset(double offset) {
    _scrollController?.scrollOffsetController.animateScroll(
      offset: offset,
      duration: const Duration(milliseconds: 200),
      curve: Curves.easeOutCubic,
    );
  }

  @override
  Widget build(BuildContext context) {
    final fontFamily = ref.watch(
      settingsProvider.select((s) => s.contentFontName),
    );
    final fontSize = ref.watch(
      settingsProvider.select((s) => s.contentFontSize),
    );
    final lineHeight = ref.watch(
      settingsProvider.select((s) => s.contentLineHeight),
    );
    final palette = _ReadingSurfacePalette.resolve(AppTheme.variant);
    final horizontalPad = MediaQuery.sizeOf(context).width < 600 ? 20.0 : 40.0;
    final l10n = context.l10n;

    return CallbackShortcuts(
      bindings: {
        const SingleActivator(LogicalKeyboardKey.escape): widget.onExit,
        if (!widget.chatOpen && !_compare) ...{
          const SingleActivator(LogicalKeyboardKey.pageDown): () =>
              _scrollByOffset(_viewportHeight * 0.78),
          const SingleActivator(LogicalKeyboardKey.pageUp): () =>
              _scrollByOffset(-_viewportHeight * 0.78),
          const SingleActivator(LogicalKeyboardKey.arrowDown): () =>
              _scrollByOffset(120),
          const SingleActivator(LogicalKeyboardKey.arrowUp): () =>
              _scrollByOffset(-120),
          const SingleActivator(LogicalKeyboardKey.home): _scrollToTop,
        },
      },
      child: Focus(
        focusNode: _focusNode,
        autofocus: true,
        child: Material(
          color: palette.backdrop,
          child: WikiTranslationView(
            key: ValueKey('immersive-${widget.page.slug}'),
            markdown: widget.page.contentMd,
            onTapWikiPage: widget.onWikiLinkTap,
            onCompareChanged: (comparing) {
              if (_compare != comparing && mounted) {
                setState(() => _compare = comparing);
              }
            },
            layoutBuilder: (translationToolbar, content) => Column(
              children: [
                _ImmersiveHudBar(
                  title: widget.page.title,
                  palette: palette,
                  progress: _progress,
                  showProgress: !_compare,
                  hasOutline: _headings.isNotEmpty && !_compare,
                  outlineOpen: _outlineOpen,
                  onExit: widget.onExit,
                  onToggleOutline: () =>
                      setState(() => _outlineOpen = !_outlineOpen),
                  translationAction: translationToolbar,
                  onOpenReadingSettings: () => showWikiReadingSettings(context),
                ),
                Expanded(
                  child: LayoutBuilder(
                    builder: (context, constraints) {
                      _viewportHeight = constraints.maxHeight;
                      final sheetMaxWidth = _compare
                          ? _kReadingMaxWidth
                          : _kImmersiveMaxWidth;
                      final hasOuterGutter =
                          constraints.maxWidth >= sheetMaxWidth + 48;
                      final autoCloseOutline = constraints.maxWidth < 1180;

                      final sheet = Center(
                        child: Container(
                          constraints: BoxConstraints(maxWidth: sheetMaxWidth),
                          margin: hasOuterGutter
                              ? const EdgeInsets.fromLTRB(
                                  AppTheme.space6,
                                  12,
                                  AppTheme.space6,
                                  12,
                                )
                              : EdgeInsets.zero,
                          decoration: BoxDecoration(
                            color: palette.paper,
                            borderRadius: hasOuterGutter
                                ? BorderRadius.circular(AppTheme.radiusLarge)
                                : BorderRadius.zero,
                            border: hasOuterGutter
                                ? Border.all(color: palette.border, width: 0.5)
                                : null,
                            boxShadow:
                                hasOuterGutter &&
                                    AppTheme.variant == AppThemeVariant.light
                                ? ShadowTokens.level1(false)
                                : null,
                          ),
                          clipBehavior: hasOuterGutter
                              ? Clip.antiAlias
                              : Clip.none,
                          child: SizedBox.expand(child: content),
                        ),
                      );

                      return Stack(
                        children: [
                          sheet,
                          if (_outlineOpen && _headings.isNotEmpty && !_compare)
                            Positioned(
                              left: 16,
                              top: 12,
                              bottom: 16,
                              width: math.min(
                                256.0,
                                constraints.maxWidth - 32,
                              ),
                              child: _ImmersiveOutlineDrawer(
                                headings: _headings,
                                activeNodeIndex: _activeHeadingNodeIndex,
                                palette: palette,
                                onSelect: (idx) =>
                                    _scrollToHeading(idx, autoCloseOutline),
                                onClose: () =>
                                    setState(() => _outlineOpen = false),
                              ),
                            ),
                          if (!widget.chatOpen)
                            Positioned(
                              right: 20,
                              bottom: 20,
                              child: Row(
                                mainAxisSize: MainAxisSize.min,
                                children: [
                                  if (_hasScrolled && !_compare) ...[
                                    _ImmersiveFloatingPill(
                                      icon: Icons.arrow_upward_rounded,
                                      label: l10n.wikiBackToTop,
                                      iconColor: AppTheme.textSecondary,
                                      onTap: _scrollToTop,
                                    ),
                                    const SizedBox(width: 8),
                                  ],
                                  _ImmersiveFloatingPill(
                                    icon: Icons.auto_awesome_outlined,
                                    label: l10n.wikiAskAi,
                                    iconColor: AppTheme.accentPrimary,
                                    onTap: widget.onOpenChat,
                                  ),
                                ],
                              ),
                            ),
                        ],
                      );
                    },
                  ),
                ),
              ],
            ),
            child: _buildEditor(
              context,
              palette: palette,
              fontFamily: fontFamily,
              fontSize: fontSize,
              lineHeight: lineHeight,
              horizontalPad: horizontalPad,
              l10n: l10n,
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildEditor(
    BuildContext context, {
    required _ReadingSurfacePalette palette,
    required String? fontFamily,
    required double fontSize,
    required double? lineHeight,
    required double horizontalPad,
    required AppLocalizations l10n,
  }) {
    final isDark = AppTheme.brightness == Brightness.dark;
    final header = Padding(
      padding: EdgeInsets.fromLTRB(horizontalPad, 34, horizontalPad, 20),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Wrap(
            spacing: 8,
            runSpacing: 6,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              Container(
                padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
                decoration: BoxDecoration(
                  color: AppTheme.surface2,
                  borderRadius: BorderRadius.circular(6),
                  border: DesignTokens.hairlineBorder(isDark),
                ),
                child: Text(
                  widget.page.kindLabel,
                  style: TextStyle(
                    fontSize: TypographyTokens.micro,
                    fontWeight: FontWeight.w500,
                    color: AppTheme.textSecondary,
                  ),
                ),
              ),
              Text(
                _formatReadingSummary(l10n, widget.page.contentMd),
                style: TextStyle(
                  fontSize: TypographyTokens.secondary,
                  color: AppTheme.textTertiary,
                ),
              ),
              for (final tag in widget.page.tags.take(3))
                Text(
                  '#$tag',
                  style: TextStyle(
                    fontSize: TypographyTokens.micro,
                    color: AppTheme.textTertiary,
                  ),
                ),
            ],
          ),
          const SizedBox(height: 14),
          SelectableText(
            widget.page.title,
            style: TextStyle(
              fontSize: (fontSize * 1.55).clamp(22.0, 30.0),
              fontWeight: FontWeight.w700,
              height: 1.32,
              letterSpacing: -0.3,
              color: AppTheme.textPrimary,
            ),
          ),
          const SizedBox(height: 18),
          Container(
            height: 1,
            color: palette.border.withValues(alpha: 0.6),
          ),
        ],
      ),
    );

    final footer = _ReadingEndFooter(
      padding: EdgeInsets.fromLTRB(horizontalPad, 44, horizontalPad, 88),
      borderColor: palette.border,
    );

    return WikiContentEditor(
      slug: widget.page.slug,
      contentMd: widget.page.contentMd,
      editable: false,
      enableSaveShortcut: false,
      relaxedReading: true,
      enableScrollController: true,
      contentPadding: EdgeInsets.symmetric(horizontal: horizontalPad),
      header: header,
      footer: footer,
      onWikiLinkTap: widget.onWikiLinkTap,
      onSave: widget.onSave,
      onSaveError: (_) {},
      onDirtyChanged: widget.onDirtyChanged,
      onEditorReady: _handleEditorReady,
      fontFamily: fontFamily,
      fontSize: fontSize,
      lineHeight: lineHeight,
      textColor: palette.text,
    );
  }
}

class _ImmersiveHudBar extends StatelessWidget {
  const _ImmersiveHudBar({
    required this.title,
    required this.palette,
    required this.progress,
    required this.showProgress,
    required this.hasOutline,
    required this.outlineOpen,
    required this.onExit,
    required this.onToggleOutline,
    required this.translationAction,
    required this.onOpenReadingSettings,
  });

  final String title;
  final _ReadingSurfacePalette palette;
  final double progress;
  final bool showProgress;
  final bool hasOutline;
  final bool outlineOpen;
  final VoidCallback onExit;
  final VoidCallback onToggleOutline;
  final Widget translationAction;
  final VoidCallback onOpenReadingSettings;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final pct = (progress * 100).round().clamp(0, 100);
    return Container(
      color: palette.hud,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          SizedBox(
            height: 48,
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 12),
              child: Row(
                children: [
                  IconButton(
                    icon: const Icon(Icons.close, size: DesignTokens.icon),
                    tooltip: l10n.wikiExitImmersive,
                    color: AppTheme.textSecondary,
                    visualDensity: VisualDensity.compact,
                    onPressed: onExit,
                  ),
                  if (hasOutline) ...[
                    const SizedBox(width: 2),
                    IconButton(
                      icon: const Icon(
                        Icons.toc_rounded,
                        size: DesignTokens.icon,
                      ),
                      tooltip: l10n.wikiOutline,
                      color: outlineOpen
                          ? AppTheme.accentPrimary
                          : AppTheme.textSecondary,
                      visualDensity: VisualDensity.compact,
                      onPressed: onToggleOutline,
                    ),
                  ],
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        fontSize: TypographyTokens.secondary,
                        fontWeight: FontWeight.w500,
                        color: AppTheme.textSecondary,
                      ),
                    ),
                  ),
                  if (showProgress) ...[
                    const SizedBox(width: 8),
                    Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 8,
                        vertical: 3,
                      ),
                      decoration: BoxDecoration(
                        color: AppTheme.surface2,
                        borderRadius: BorderRadius.circular(6),
                      ),
                      child: Text(
                        '$pct%',
                        style: TextStyle(
                          fontSize: TypographyTokens.micro,
                          fontWeight: FontWeight.w500,
                          fontFeatures: const [FontFeature.tabularFigures()],
                          color: AppTheme.textTertiary,
                        ),
                      ),
                    ),
                  ],
                  const SizedBox(width: 4),
                  translationAction,
                  IconButton(
                    icon: const Icon(
                      Icons.format_size,
                      size: DesignTokens.icon,
                    ),
                    tooltip: l10n.wikiReadingSettingsHelp,
                    color: AppTheme.textSecondary,
                    visualDensity: VisualDensity.compact,
                    onPressed: onOpenReadingSettings,
                  ),
                ],
              ),
            ),
          ),
          SizedBox(
            height: 2,
            child: Stack(
              fit: StackFit.expand,
              children: [
                ColoredBox(color: palette.border.withValues(alpha: 0.45)),
                if (showProgress)
                  FractionallySizedBox(
                    alignment: Alignment.centerLeft,
                    widthFactor: progress.clamp(0.0, 1.0),
                    child: ColoredBox(
                      color: AppTheme.accentPrimary.withValues(alpha: 0.8),
                    ),
                  ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _ImmersiveOutlineDrawer extends StatelessWidget {
  const _ImmersiveOutlineDrawer({
    required this.headings,
    required this.activeNodeIndex,
    required this.palette,
    required this.onSelect,
    required this.onClose,
  });

  final List<_ImmersiveHeading> headings;
  final int? activeNodeIndex;
  final _ReadingSurfacePalette palette;
  final ValueChanged<int> onSelect;
  final VoidCallback onClose;

  @override
  Widget build(BuildContext context) {
    final isDark = AppTheme.brightness == Brightness.dark;
    return Container(
      decoration: BoxDecoration(
        color: AppTheme.surface2,
        borderRadius: BorderRadius.circular(AppTheme.radiusLarge),
        border: Border.all(color: palette.border, width: 0.8),
        boxShadow: ShadowTokens.level2(isDark),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(14, 10, 6, 8),
            child: Row(
              children: [
                Icon(
                  Icons.toc_rounded,
                  size: 16,
                  color: AppTheme.textSecondary,
                ),
                const SizedBox(width: 6),
                Expanded(
                  child: Text(
                    context.l10n.wikiOutline,
                    style: TextStyle(
                      fontSize: TypographyTokens.secondary,
                      fontWeight: FontWeight.w600,
                      color: AppTheme.textPrimary,
                    ),
                  ),
                ),
                IconButton(
                  icon: const Icon(Icons.close, size: 16),
                  visualDensity: VisualDensity.compact,
                  tooltip: context.l10n.close,
                  onPressed: onClose,
                ),
              ],
            ),
          ),
          Divider(height: 1, color: palette.border.withValues(alpha: 0.55)),
          Expanded(
            child: ListView.builder(
              padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 8),
              itemCount: headings.length,
              itemBuilder: (context, index) {
                final item = headings[index];
                final active = item.nodeIndex == activeNodeIndex;
                return Material(
                  color: Colors.transparent,
                  child: InkWell(
                    borderRadius: BorderRadius.circular(8),
                    onTap: () => onSelect(item.nodeIndex),
                    child: Container(
                      padding: EdgeInsets.fromLTRB(
                        10.0 + (item.level - 1) * 12.0,
                        7,
                        10,
                        7,
                      ),
                      decoration: active
                          ? BoxDecoration(
                              color: AppTheme.accentPrimary.withValues(
                                alpha: 0.12,
                              ),
                              borderRadius: BorderRadius.circular(8),
                            )
                          : null,
                      child: Text(
                        item.title,
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          fontSize: TypographyTokens.secondary,
                          fontWeight: active
                              ? FontWeight.w600
                              : (item.level == 1
                                    ? FontWeight.w500
                                    : FontWeight.w400),
                          color: active
                              ? AppTheme.accentPrimary
                              : AppTheme.textSecondary,
                          height: 1.35,
                        ),
                      ),
                    ),
                  ),
                );
              },
            ),
          ),
        ],
      ),
    );
  }
}

class _ImmersiveFloatingPill extends StatelessWidget {
  const _ImmersiveFloatingPill({
    required this.icon,
    required this.label,
    required this.iconColor,
    required this.onTap,
  });

  final IconData icon;
  final String label;
  final Color iconColor;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final isDark = AppTheme.brightness == Brightness.dark;
    return Container(
      decoration: BoxDecoration(
        color: AppTheme.surface2,
        borderRadius: BorderRadius.circular(12),
        border: Border.all(
          color: AppTheme.boundaryColor.withValues(alpha: 0.8),
          width: 0.8,
        ),
        boxShadow: ShadowTokens.level1(isDark),
      ),
      child: Material(
        color: Colors.transparent,
        child: InkWell(
          borderRadius: BorderRadius.circular(12),
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(icon, size: DesignTokens.icon, color: iconColor),
                const SizedBox(width: 6),
                Text(
                  label,
                  style: TextStyle(
                    fontSize: TypographyTokens.secondary,
                    fontWeight: FontWeight.w500,
                    color: AppTheme.textSecondary,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// 相关页面行（知识关系网 P3，提案 2026-10-19）。
///
/// 数据来自知识详情的派生读（details.relations）；人工边可删，「+」从页列表
/// 拉取候选；衍生边（tags 命中标题）不在此删——去改 tags 让事实消失。
/// 独立成公开组件以便单测（详情页头部与 widget 测试共用）。
class RelatedPagesRow extends ConsumerStatefulWidget {
  const RelatedPagesRow({super.key, required this.slug});

  final String slug;

  @override
  ConsumerState<RelatedPagesRow> createState() => _RelatedPagesRowState();
}

class _RelatedPagesRowState extends ConsumerState<RelatedPagesRow> {
  @override
  Widget build(BuildContext context) {
    final detailsAsync = ref.watch(knowledgeDetailsProvider(widget.slug));
    final relations = detailsAsync.value?.relations ?? const [];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              context.l10n.wikiRelatedPages,
              style: TextStyle(
                fontSize: 11,
                fontWeight: FontWeight.w600,
                color: AppTheme.textTertiary,
                letterSpacing: 0.5,
              ),
            ),
            const SizedBox(width: 4),
            InkWell(
              onTap: () => _showAddRelatedDialog(context),
              borderRadius: BorderRadius.circular(AppTheme.radiusFull),
              child: Padding(
                padding: const EdgeInsets.all(2),
                child: Icon(Icons.add, size: 14, color: AppTheme.textTertiary),
              ),
            ),
          ],
        ),
        if (relations.isNotEmpty) ...[
          const SizedBox(height: AppTheme.space2),
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              for (final r in relations)
                RelatedPageChip(
                  relation: r,
                  pageSlug: widget.slug,
                  onOpen: (slug, title) =>
                      openWikiTab(ref, PageTabEntry(slug: slug, title: title)),
                  onRemove: r.origin == 'human'
                      ? () => _removeRelatedPage(context, r.id)
                      : null,
                ),
            ],
          ),
        ],
      ],
    );
  }

  Future<void> _removeRelatedPage(
    BuildContext context,
    String relationId,
  ) async {
    try {
      final repo = ref.read(knowledgeRepositoryProvider);
      await repo.removeRelatedPage(widget.slug, relationId);
      ref.invalidate(knowledgeDetailsProvider(widget.slug));
    } catch (e) {
      if (!context.mounted) return;
      showAppError(context, context.l10n.delete, e);
    }
  }

  Future<void> _showAddRelatedDialog(BuildContext context) async {
    final details = ref.read(knowledgeDetailsProvider(widget.slug)).value;
    final existing = details?.relations.map((r) => r.otherSlug).toSet() ?? {};
    final pages = await ref.read(wikiPagesProvider.future);
    if (!context.mounted) return;
    final candidates = pages
        .where(
          (p) =>
              p.slug != widget.slug &&
              p.status != 'archived' &&
              !existing.contains(p.slug),
        )
        .toList();
    final picked = await showDialog<WikiPageMeta>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(context.l10n.wikiAddRelatedPage),
        content: SizedBox(
          width: 360,
          child: candidates.isEmpty
              ? Padding(
                  padding: const EdgeInsets.all(12),
                  child: Text(context.l10n.wikiNoRelatedCandidates),
                )
              : ListView.builder(
                  shrinkWrap: true,
                  itemCount: candidates.length,
                  itemBuilder: (context, index) => ListTile(
                    dense: true,
                    title: Text(
                      candidates[index].title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                    ),
                    subtitle: Text(
                      candidates[index].slug,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                    ),
                    onTap: () => Navigator.of(context).pop(candidates[index]),
                  ),
                ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(),
            child: Text(context.l10n.cancel),
          ),
        ],
      ),
    );
    if (picked == null || !context.mounted) return;
    try {
      final repo = ref.read(knowledgeRepositoryProvider);
      await repo.addRelatedPage(widget.slug, picked.slug);
      ref.invalidate(knowledgeDetailsProvider(widget.slug));
    } catch (e) {
      if (!context.mounted) return;
      showAppError(context, context.l10n.save, e);
    }
  }
}

/// 内容对话的气泡（用户右对齐高亮，AI 左侧带头像）
