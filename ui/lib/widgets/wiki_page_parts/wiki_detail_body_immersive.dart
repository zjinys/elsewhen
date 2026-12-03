part of '../wiki_page_detail_view.dart';

//! 沉浸模式遮罩、分区条与分区内容渲染。
/// 进入沉浸阅读：创建全屏覆盖层并插入 app Overlay（盖住含左侧导航在内的整个窗口）。
extension _WikiPageBodyImmersive on _WikiPageBodyState {
  void _showImmersive() {
    if (_immersiveEntry != null) return;
    final overlay = Overlay.of(context);
    final entry = OverlayEntry(builder: _buildImmersiveOverlay);
    _immersiveEntry = entry;
    overlay.insert(entry);
  }

  /// 退出沉浸阅读：从 Overlay 移除覆盖层。
  void _hideImmersive() {
    _immersiveEntry?.remove();
    _immersiveEntry = null;
  }

  Widget _buildNormalBody(BuildContext context) {
    return WikiTranslationView(
      markdown: widget.page.contentMd,
      editing: _editing || _section != _WikiPageSection.content,
      onTapWikiPage: _openWikiPageFromSlug,
      layoutBuilder: (toolbar, content) => DefaultTabController(
        length: _WikiPageSection.values.length,
        initialIndex: _section.index,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            _buildHeader(context),
            if (widget.page.status == 'archived') _buildArchivedBanner(context),
            if (_editError != null) _buildEditErrorBar(),
            _buildSectionBar(translationActions: toolbar),

            Expanded(
              child: LayoutBuilder(
                builder: (context, constraints) {
                  // 手机/窄窗：margin 收到 8、不压 760 上限——panel 铺满正文区，
                  // 避免浮动小窗在最矮可用区里只剩半屏；宽屏保持原尺寸逻辑。
                  final width = math.min(
                    720.0,
                    math.max(
                      0.0,
                      constraints.maxWidth -
                          (constraints.maxWidth < 700 ? 8 : 24),
                    ),
                  );
                  final height = constraints.maxWidth < 700
                      ? math.max(0.0, constraints.maxHeight - 4)
                      : math.min(
                          760.0,
                          math.max(0.0, constraints.maxHeight - 24),
                        );
                  final maxX = math.max(0.0, constraints.maxWidth - width);
                  final maxY = math.max(0.0, constraints.maxHeight - height);
                  final x = _chatPosition == null
                      ? maxX - 12
                      : _chatPosition!.dx.clamp(0.0, maxX);
                  final y = _chatPosition == null
                      ? maxY - 12
                      : _chatPosition!.dy.clamp(0.0, maxY);
                  return Stack(
                    children: [
                      Positioned.fill(child: content),
                      if (!_chatOpen)
                        Positioned(
                          right: 16,
                          bottom: 16,
                          child: FloatingActionButton.small(
                            // 每个页面 body 一个唯一 tag。详情页用 IndexedStack
                            // 同时挂载多个 page tab；固定字符串会让多个 FAB 共享
                            // tag，路由切换时 Hero 扫描抛
                            // 「multiple heroes share the same tag」。
                            heroTag: _chatFabHeroTag,
                            tooltip: context.l10n.wikiDiscussPage,
                            onPressed: () => _updateBody(() {
                              _chatOpen = true;
                              _chatInitialized = true;
                            }),
                            child: const Icon(Icons.auto_awesome_outlined),
                          ),
                        ),
                      // 沉浸期间正常态聊天面板不挂载：沉浸覆盖层里有同 slug 的另一个
                      // panel，并存会成两个独立实例（各自调 AI 后端），状态会乱。
                      if (_chatInitialized && _immersiveEntry == null)
                        Positioned(
                          left: x,
                          top: y,
                          width: width,
                          height: height,
                          child: Offstage(
                            offstage: !_chatOpen,
                            child: Material(
                              elevation: 12,
                              borderRadius: BorderRadius.circular(
                                AppTheme.radiusMedium,
                              ),
                              clipBehavior: Clip.antiAlias,
                              child: WikiAiChatPanel(
                                slug: widget.page.slug,
                                onMinimize: () =>
                                    _updateBody(() => _chatOpen = false),
                                onDragUpdate: (delta) => _updateBody(() {
                                  _chatPosition = Offset(
                                    (x + delta.dx).clamp(0.0, maxX),
                                    (y + delta.dy).clamp(0.0, maxY),
                                  );
                                }),
                              ),
                            ),
                          ),
                        ),
                    ],
                  );
                },
              ),
            ),

            _buildFooter(),
          ],
        ),
      ),
      child: _buildSectionContent(),
    );
  }

  /// 沉浸阅读覆盖层：不透明全屏，盖住所有 chrome。
  /// 内容由 [_ImmersiveReaderView] 承载（顶部精简 HUD + 阅读进度 + 目录大纲 +
  /// 舒展暖纸阅读面 + 回到顶部/AI 对话入口），外层复用正常态同一份可拖动 AI 对话浮窗。
  Widget _buildImmersiveOverlay(BuildContext context) {
    return CallbackShortcuts(
      bindings: {
        const SingleActivator(LogicalKeyboardKey.escape): _hideImmersive,
      },
      // StatefulBuilder：覆盖层是独立 OverlayEntry，不随 _WikiPageBody 的 build 重建。
      // 聊天开合 / 拖动 / 最小化这些交互要触发覆盖层自身重建，故用它的局部 setState。
      child: StatefulBuilder(
        builder: (context, setOverlayState) => LayoutBuilder(
          builder: (context, constraints) {
            // 聊天面板定位逻辑与正常态一致（同一份 _chatPosition / 夹取范围）。
            // 手机/窄窗：margin 收到 8、不压 760 上限，沉浸层里 panel 基本铺满全屏。
            final width = math.min(
              720.0,
              math.max(
                0.0,
                constraints.maxWidth - (constraints.maxWidth < 700 ? 8 : 24),
              ),
            );
            final height = constraints.maxWidth < 700
                ? math.max(0.0, constraints.maxHeight - 4)
                : math.min(760.0, math.max(0.0, constraints.maxHeight - 24));
            final maxX = math.max(0.0, constraints.maxWidth - width);
            final maxY = math.max(0.0, constraints.maxHeight - height);
            final x = _chatPosition == null
                ? maxX - 12
                : _chatPosition!.dx.clamp(0.0, maxX);
            final y = _chatPosition == null
                ? maxY - 12
                : _chatPosition!.dy.clamp(0.0, maxY);
            return Stack(
              children: [
                // 沉浸覆盖层是只读的，不能复用正常态 _editorKey（正常态仍挂载在底层，会 Duplicate GlobalKey）。
                Positioned.fill(
                  child: _ImmersiveReaderView(
                    page: widget.page,
                    onExit: _hideImmersive,
                    onWikiLinkTap: _openWikiPageFromSlug,
                    onSave: _persistEdit,
                    onDirtyChanged: _setDirty,
                    chatOpen: _chatOpen,
                    onOpenChat: () => setOverlayState(() {
                      _chatOpen = true;
                      _chatInitialized = true;
                    }),
                  ),
                ),
                // AI 聊天面板（可拖动、可最小化），与正常态同一份状态。
                if (_chatInitialized)
                  Positioned(
                    left: x,
                    top: y,
                    width: width,
                    height: height,
                    child: Offstage(
                      offstage: !_chatOpen,
                      child: Material(
                        elevation: 12,
                        borderRadius: BorderRadius.circular(
                          AppTheme.radiusMedium,
                        ),
                        clipBehavior: Clip.antiAlias,
                        child: WikiAiChatPanel(
                          slug: widget.page.slug,
                          onMinimize: () =>
                              setOverlayState(() => _chatOpen = false),
                          onDragUpdate: (delta) => setOverlayState(() {
                            _chatPosition = Offset(
                              (x + delta.dx).clamp(0.0, maxX),
                              (y + delta.dy).clamp(0.0, maxY),
                            );
                          }),
                        ),
                      ),
                    ),
                  ),
              ],
            );
          },
        ),
      ),
    );
  }

  /// 小节标签文案：素材页的「内容」显示为「原文」（只读）；窄屏时
  /// 「来源与修订」缩写为「来源」，为右侧操作组让出宽度。
  String _sectionTabLabel(_WikiPageSection section, bool compact) {
    if (section == _WikiPageSection.content && !_canEdit) {
      return context.l10n.wikiOriginal;
    }
    if (compact && section == _WikiPageSection.sources) {
      return context.l10n.wikiSources;
    }
    return switch (section) {
      _WikiPageSection.content => context.l10n.wikiContent,
      _WikiPageSection.outputs => context.l10n.wikiOutputs,
      _WikiPageSection.relations => context.l10n.wikiRelations,
      _WikiPageSection.sources => context.l10n.wikiSourcesRevisions,
    };
  }

  Widget _buildSectionBar({Widget? translationActions}) {
    return Container(
      height: 48,
      padding: const EdgeInsets.symmetric(horizontal: AppTheme.space6),
      decoration: BoxDecoration(
        border: Border(bottom: BorderSide(color: AppTheme.surface3)),
      ),
      child: LayoutBuilder(
        builder: (context, constraints) {
          // 窄视口（<480 内宽，对应 ~528 以下窗口）下编辑操作收成紧凑态，
          // 避免「取消/完成」按钮把 Tab 栏挤到溢出。
          final compact = constraints.maxWidth < 900;
          return Row(
            // 不自适应时 TabBar 用自然宽度（isScrollable），宽度随内容；
            // spaceBetween 让 Tab 组贴左、编辑操作居中、聊天贴右。
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Flexible(
                child: TabBar(
                  controller: _sectionController,
                  isScrollable: true,
                  tabAlignment: TabAlignment.start,
                  labelColor: AppTheme.textPrimary,
                  unselectedLabelColor: AppTheme.textTertiary,
                  indicatorColor: AppTheme.accentPrimary,
                  indicatorWeight: 2,
                  labelStyle: const TextStyle(
                    fontSize: TypographyTokens.secondary,
                    fontWeight: FontWeight.w600,
                  ),
                  unselectedLabelStyle: const TextStyle(
                    fontSize: TypographyTokens.secondary,
                  ),
                  // 窄屏收紧标签左右留白：4 个标签自然宽 ≈ 240px，不加紧时
                  // 加上右侧操作组在 360dp 手机上溢出，Tab 直接盖到图标上。
                  labelPadding: EdgeInsets.symmetric(
                    horizontal: compact ? 6 : 12,
                  ),
                  dividerColor: Colors.transparent,
                  onTap: (index) => _updateBody(() {
                    _section = _WikiPageSection.values[index];
                  }),
                  tabs: [
                    for (final section in _WikiPageSection.values)
                      Tab(text: _sectionTabLabel(section, compact)),
                  ],
                ),
              ),
              if (_section == _WikiPageSection.content) ...[
                // 右侧操作组：「正文阅读设置」永远贴最右；沉浸阅读恒在，排
                // 在它左侧；编辑操作（编辑正文/取消/完成）只在可编辑页出现，
                // 排最左——编辑按钮显隐不影响右侧两个阅读按钮的位置。
                // 三个操作按视口宽度统一：宽 = 图标 + 文字，窄 = 纯图标。
                Row(
                  mainAxisSize: MainAxisSize.min,
                  spacing: 6,
                  children: [
                    if (!_editing && translationActions != null)
                      translationActions,
                    if (_canEdit) _buildInlineEditActions(compact: compact),
                    if (!_editing &&
                        widget.page.status != 'archived' &&
                        widget.page.area != 'derivative')
                      _barAction(
                        compact: compact,
                        icon: Icons.archive_outlined,
                        label: context.l10n.wikiArchivePage,
                        tooltip: context.l10n.wikiArchivePage,
                        onPressed: _confirmArchivePage,
                      ),
                    // 沉浸阅读：隐藏标题栏 / Tab 栏 / 页脚 / 侧栏，只留正文 + AI
                    // 聊天入口。覆盖层是只读的，与可编辑性无关，故素材页
                    // （source/note 只读）同样要有入口——放在编辑组之外。
                    _barAction(
                      compact: compact,
                      icon: Icons.menu_book_outlined,
                      label: context.l10n.wikiImmersive,
                      tooltip: context.l10n.wikiImmersiveHelp,
                      onPressed: _showImmersive,
                    ),
                    // 正文阅读参数（AA 浮层：字体/字号/行距，两层覆盖模型）。
                    _barAction(
                      compact: compact,
                      icon: Icons.format_size,
                      label: context.l10n.wikiReadingSettings,
                      tooltip: context.l10n.wikiReadingSettingsHelp,
                      onPressed: () => showWikiReadingSettings(context),
                    ),
                  ],
                ),
              ],
            ],
          );
        },
      ),
    );
  }

  Widget _buildSectionContent() {
    final isReading = _section == _WikiPageSection.content && !_editing;
    return Padding(
      padding: EdgeInsets.fromLTRB(
        AppTheme.space6,
        AppTheme.space3,
        AppTheme.space6,
        isReading ? AppTheme.space3 : 0,
      ),
      child: Align(
        alignment: Alignment.topLeft,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: _kReadingMaxWidth),
          child: switch (_section) {
            _WikiPageSection.content => _buildNormalContentPane(context),
            _WikiPageSection.relations => SingleChildScrollView(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  if (widget.page.basedOn != null)
                    WikiSourceLink(slug: widget.page.basedOn!),
                  KnowledgeOriginLinks(slug: widget.page.slug),
                  _EntityMergeControls(page: widget.page),
                  _EntityFacts(slug: widget.page.slug),
                  _EntityRelatedTodos(page: widget.page),
                  _EntityGuidance(slug: widget.page.slug),
                ],
              ),
            ),
            _WikiPageSection.outputs => KnowledgeOutputsSection(
              page: widget.page,
            ),
            _WikiPageSection.sources => KnowledgeSourcesSection(
              page: widget.page,
            ),
          },
        ),
      ),
    );
  }

  /// 常规详情页正文区：浏览态采用护目纸面卡片 + 舒适行宽(880px) + 舒展行距与块距，
  /// 切换编辑态时保持原编辑器直铺视图以便修改保存。
  Widget _buildNormalContentPane(BuildContext context) {
    final fontFamily = ref.watch(
      settingsProvider.select((s) => s.contentFontName),
    );
    final fontSize = ref.watch(
      settingsProvider.select((s) => s.contentFontSize),
    );
    final lineHeight = ref.watch(
      settingsProvider.select((s) => s.contentLineHeight),
    );
    return LayoutBuilder(
      builder: (context, constraints) {
        final editing = _editing;
        final isFramed = !editing && constraints.maxWidth >= 600;
        final compact = constraints.maxWidth < 560;
        final horizontalPad = editing
            ? AppTheme.space6
            : (compact ? AppTheme.space4 : 32.0);
        final palette = _ReadingSurfacePalette.resolve(AppTheme.variant);

        final editor = WikiContentEditor(
          key: _editorKey,
          slug: widget.page.slug,
          contentMd: widget.page.contentMd,
          editable: editing,
          relaxedReading: !editing,
          contentPadding: EdgeInsets.symmetric(horizontal: horizontalPad),
          header: editing
              ? null
              : Padding(
                  padding: EdgeInsets.fromLTRB(
                    horizontalPad,
                    20,
                    horizontalPad,
                    12,
                  ),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        _formatReadingSummary(
                          context.l10n,
                          widget.page.contentMd,
                        ),
                        style: TextStyle(
                          fontSize: TypographyTokens.micro,
                          color: AppTheme.textTertiary,
                        ),
                      ),
                      const SizedBox(height: 10),
                      Container(
                        height: 1,
                        color: palette.border.withValues(alpha: 0.45),
                      ),
                    ],
                  ),
                ),
          footer: editing
              ? null
              : _ReadingEndFooter(
                  padding: EdgeInsets.fromLTRB(
                    horizontalPad,
                    36,
                    horizontalPad,
                    56,
                  ),
                  borderColor: palette.border,
                ),
          textColor: editing ? null : palette.text,
          onWikiLinkTap: _openWikiPageFromSlug,
          onSave: _persistEdit,
          onSaveError: (e) {
            if (!mounted || e is _SaveCancelled) return;
            _updateBody(() => _editError = e);
          },
          onDirtyChanged: _setDirty,
          fontFamily: fontFamily,
          fontSize: fontSize,
          lineHeight: lineHeight,
        );

        if (!isFramed) return editor;
        return Container(
          constraints: const BoxConstraints(maxWidth: 880),
          decoration: BoxDecoration(
            color: palette.paper,
            borderRadius: BorderRadius.circular(AppTheme.radiusMedium),
            border: Border.all(color: palette.border, width: 0.5),
            boxShadow: AppTheme.variant == AppThemeVariant.light
                ? ShadowTokens.level1(false)
                : null,
          ),
          clipBehavior: Clip.antiAlias,
          child: editor,
        );
      },
    );
  }

  Widget _buildInlineEditActions({bool compact = false}) {
    if (_editing) {
      return Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (compact)
            IconButton(
              tooltip: context.l10n.cancel,
              visualDensity: VisualDensity.compact,
              onPressed: _saving ? null : _cancelEditing,
              icon: const Icon(Icons.close, size: 18),
            )
          else ...[
            TextButton(
              onPressed: _saving ? null : _cancelEditing,
              child: Text(context.l10n.cancel),
            ),
            const SizedBox(width: 2),
          ],
          FilledButton(
            onPressed: _saving ? null : _finishEditing,
            style: FilledButton.styleFrom(
              minimumSize: const Size(58, 32),
              padding: EdgeInsets.symmetric(horizontal: compact ? 8 : 12),
            ),
            child: _saving
                ? const SizedBox(
                    width: DesignTokens.iconMicro,
                    height: DesignTokens.iconMicro,
                    child: CircularProgressIndicator(strokeWidth: 2),
                  )
                : Text(context.l10n.done),
          ),
        ],
      );
    }
    // 活跃状态仅提供「归档」；物理永久删除收敛在已归档态横幅内，避免日常工具栏重复与误删。
    return _barAction(
      compact: compact,
      icon: Icons.edit_outlined,
      label: context.l10n.wikiEditContent,
      tooltip: context.l10n.wikiEditContent,
      onPressed: _enterEditing,
    );
  }

  /// P5b：业务删除。同步库内先捕获 deleted 变更再物理删除；删除后关闭本页
  /// tab（对端离线迟到编辑会成为 wiki_page_deleted 冲突候选，不静默覆盖）。
  Future<void> _confirmDeletePage() async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) => AlertDialog(
        backgroundColor: AppTheme.surface1,
        title: Text(
          context.l10n.wikiDeleteQuestion,
          style: TextStyle(color: AppTheme.textPrimary, fontSize: 16),
        ),
        content: Text(
          dialogContext.l10n.wikiDeleteHelp(widget.page.title),
          style: TextStyle(fontSize: 14, color: AppTheme.textSecondary),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(dialogContext).pop(false),
            child: Text(
              dialogContext.l10n.cancel,
              style: TextStyle(color: AppTheme.textSecondary),
            ),
          ),
          TextButton(
            onPressed: () => Navigator.of(dialogContext).pop(true),
            child: Text(
              context.l10n.delete,
              style: TextStyle(color: AppTheme.error),
            ),
          ),
        ],
      ),
    );
    if (confirmed != true || !mounted) return;
    _updateBody(() => _saving = true);
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.deleteWikiPage(slug: widget.page.slug);
      ref.invalidate(wikiPageProvider(widget.page.slug));
      ref.invalidate(wikiPagesProvider);
      ref.invalidate(archivedWikiPagesProvider);
      if (!mounted) return;
      closeWikiTab(ref, 'page-${widget.page.slug}');
    } catch (error) {
      if (!mounted) return;
      showAppError(context, context.l10n.wikiDeletePage, error);
    } finally {
      if (mounted) _updateBody(() => _saving = false);
    }
  }

  Widget _buildArchivedBanner(BuildContext context) {
    final isRejected = widget.page.opinion == 'reject';
    final dark = AppTheme.brightness == Brightness.dark;
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.symmetric(
        horizontal: AppTheme.space6,
        vertical: AppTheme.space2,
      ),
      decoration: BoxDecoration(
        color: AppTheme.surface1.withValues(alpha: dark ? 0.5 : 0.72),
        border: Border(bottom: DesignTokens.hairlineSide(dark)),
      ),
      child: Align(
        alignment: Alignment.centerLeft,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: _kReadingMaxWidth),
          child: Row(
            children: [
              Icon(
                isRejected ? Icons.block_outlined : Icons.inventory_2_outlined,
                size: DesignTokens.iconMicro,
                color: AppTheme.textSecondary,
              ),
              const SizedBox(width: AppTheme.space2),
              Expanded(
                child: Text(
                  isRejected
                      ? context.l10n.wikiRejectedArchivedBanner
                      : context.l10n.wikiArchivedBanner,
                  style: TextStyle(
                    fontSize: TypographyTokens.secondary,
                    color: AppTheme.textSecondary,
                  ),
                ),
              ),
              if (!isRejected) ...[
                const SizedBox(width: AppTheme.space3),
                OutlinedButton.icon(
                  onPressed: _saving ? null : _unarchivePage,
                  icon: const Icon(
                    Icons.unarchive_outlined,
                    size: DesignTokens.iconMicro,
                  ),
                  label: Text(context.l10n.wikiUnarchivePage),
                  style: OutlinedButton.styleFrom(
                    minimumSize: const Size(0, 30),
                    padding: const EdgeInsets.symmetric(
                      horizontal: 10,
                      vertical: 4,
                    ),
                    textStyle: const TextStyle(
                      fontSize: TypographyTokens.secondary,
                      fontWeight: FontWeight.w500,
                    ),
                  ),
                ),
                if (_canEdit) ...[
                  const SizedBox(width: AppTheme.space2),
                  TextButton.icon(
                    onPressed: _saving ? null : _confirmDeletePage,
                    icon: const Icon(
                      Icons.delete_outline,
                      size: DesignTokens.iconMicro,
                    ),
                    label: Text(context.l10n.wikiDeletePage),
                    style: TextButton.styleFrom(
                      foregroundColor: AppTheme.error,
                      minimumSize: const Size(0, 30),
                      padding: const EdgeInsets.symmetric(
                        horizontal: 10,
                        vertical: 4,
                      ),
                      textStyle: const TextStyle(
                        fontSize: TypographyTokens.secondary,
                        fontWeight: FontWeight.w500,
                      ),
                    ),
                  ),
                ],
              ],
            ],
          ),
        ),
      ),
    );
  }

  Future<void> _confirmArchivePage() async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) => GlassDialog(
        title: Text(dialogContext.l10n.wikiArchiveQuestion),
        content: Text(
          dialogContext.l10n.wikiArchiveHelp(widget.page.title),
          style: TextStyle(
            fontSize: TypographyTokens.body,
            color: AppTheme.textSecondary,
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(dialogContext).pop(false),
            child: Text(
              dialogContext.l10n.cancel,
              style: TextStyle(color: AppTheme.textSecondary),
            ),
          ),
          FilledButton(
            onPressed: () => Navigator.of(dialogContext).pop(true),
            child: Text(dialogContext.l10n.wikiArchivePage),
          ),
        ],
      ),
    );
    if (confirmed != true || !mounted) return;
    _updateBody(() => _saving = true);
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.archiveWikiPage(slug: widget.page.slug);
      ref.invalidate(wikiPageProvider(widget.page.slug));
      ref.invalidate(wikiPagesProvider);
      ref.invalidate(archivedWikiPagesProvider);
      if (!mounted) return;
      FeedbackToast.of(context).show(
        SnackBar(
          content: Text(context.l10n.wikiArchivedSuccess(widget.page.title)),
        ),
      );
    } catch (error) {
      if (!mounted) return;
      showAppError(context, context.l10n.wikiArchivePage, error);
    } finally {
      if (mounted) _updateBody(() => _saving = false);
    }
  }

  Future<void> _unarchivePage() async {
    _updateBody(() => _saving = true);
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.unarchiveWikiPage(slug: widget.page.slug);
      ref.invalidate(wikiPageProvider(widget.page.slug));
      ref.invalidate(wikiPagesProvider);
      ref.invalidate(archivedWikiPagesProvider);
      if (!mounted) return;
      FeedbackToast.of(context).show(
        SnackBar(
          content: Text(context.l10n.wikiUnarchivedSuccess(widget.page.title)),
        ),
      );
    } catch (error) {
      if (!mounted) return;
      showAppError(context, context.l10n.wikiUnarchivePage, error);
    } finally {
      if (mounted) _updateBody(() => _saving = false);
    }
  }

  /// section bar 右侧操作的统一样式，供「编辑正文 / 沉浸阅读 / 阅读设置」共用：
  /// - 宽视口（!compact）：图标 + 文字的 tonal 标签按钮，统一 32 高、15 图标、
  ///   10 横向 padding，保证三者同高同距。
  /// - 窄视口（compact）：纯图标按钮，统一 18 图标 + tooltip，避免挤爆 Tab 栏。
}
