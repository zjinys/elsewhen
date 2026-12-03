part of '../knowledge_workflows.dart';

//! 知识库列表（分页加载+条目卡+批量复审）

class KnowledgeLibrary extends ConsumerStatefulWidget {
  const KnowledgeLibrary({super.key});
  @override
  ConsumerState<KnowledgeLibrary> createState() => _LibraryState();
}

String _cleanLibrarySnippet(String text) {
  return text
      .replaceAll(RegExp(r'!\[.*?\](\(.*?\)|\[.*?\])?'), '')
      .replaceAll(RegExp(r'\[(.*?)\](\(.*?\)|\[.*?\])?'), r'$1')
      .replaceAll(RegExp(r'#+\s*'), '')
      .replaceAll(RegExp(r'(\*\*|__|\*|_|`)'), '')
      .trim();
}

class _LibraryState extends ConsumerState<KnowledgeLibrary> {
  final _query = TextEditingController();
  String? _area, _kind, _state;
  Object? _error;
  List<api.LibraryEntry> _items = [];
  bool _busy = false, _more = false;
  int _request = 0;
  Timer? _debounce;
  @override
  void initState() {
    super.initState();
    ref.listenManual(wikiLibraryTagProvider, (_, next) {
      _debounce?.cancel();
      _load();
    });
    _load();
    // 输入变化时重建（suffixIcon 显隐依赖 _query.text）。
    _query.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    _debounce?.cancel();
    _query.dispose();
    super.dispose();
  }

  Future<void> _load({bool more = false}) async {
    final request = ++_request;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final page = await ref
          .read(knowledgeRepositoryProvider)
          .browse(
            _query.text.trim(),
            _area,
            _kind,
            ref.read(wikiLibraryTagProvider),
            _state,
            more ? _items.length : 0,
          );
      if (mounted && request == _request) {
        setState(() {
          _items = more ? [..._items, ...page.items] : page.items;
          _more = page.hasMore;
        });
      }
    } catch (e) {
      if (mounted && request == _request) {
        setState(() => _error = e);
      }
    } finally {
      if (mounted && request == _request) setState(() => _busy = false);
    }
  }

  void _search() {
    _debounce?.cancel();
    _debounce = Timer(const Duration(milliseconds: 300), () => _load());
  }

  Future<void> _chooseTag() async {
    final selected = await showDialog<String>(
      context: context,
      builder: (_) => const WikiTagPicker(),
    );
    if (selected == null || !mounted) return;
    ref
        .read(wikiLibraryTagProvider.notifier)
        .set(selected.isEmpty ? null : selected);
  }

  Widget _filter(
    String label,
    String? value,
    Map<String, String> labels,
    void Function(String?) update,
  ) {
    final isDark = Theme.of(context).brightness == Brightness.dark;
    final active = value != null;
    return Container(
      height: 34,
      padding: const EdgeInsets.symmetric(horizontal: 10),
      decoration: BoxDecoration(
        color: active
            ? AppTheme.accentPrimary.withValues(alpha: 0.1)
            : AppTheme.surface1,
        borderRadius: BorderRadius.circular(8),
        border: active
            ? Border.all(
                color: AppTheme.accentPrimary.withValues(alpha: 0.45),
                width: 0.8,
              )
            : DesignTokens.hairlineBorder(isDark),
      ),
      child: DropdownButtonHideUnderline(
        child: DropdownButton<String>(
          value: value,
          isDense: true,
          dropdownColor: AppTheme.surface2,
          borderRadius: BorderRadius.circular(8),
          icon: Padding(
            padding: const EdgeInsets.only(left: 4),
            child: Icon(
              Icons.keyboard_arrow_down_rounded,
              size: DesignTokens.icon,
              color: active ? AppTheme.accentInk : AppTheme.textTertiary,
            ),
          ),
          style: TextStyle(
            fontSize: TypographyTokens.secondary,
            fontWeight: active ? FontWeight.w600 : FontWeight.w500,
            color: active ? AppTheme.accentInk : AppTheme.textSecondary,
          ),
          hint: Text(
            label,
            style: TextStyle(
              fontSize: TypographyTokens.secondary,
              color: AppTheme.textSecondary,
            ),
          ),
          items: [
            DropdownMenuItem<String>(
              value: null,
              child: Text(
                context.l10n.libraryAllFilter(label),
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(
                  fontSize: TypographyTokens.secondary,
                  color: AppTheme.textSecondary,
                ),
              ),
            ),
            for (final e in labels.entries)
              DropdownMenuItem(
                value: e.key,
                child: Text(
                  e.value,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    fontSize: TypographyTokens.secondary,
                    color: AppTheme.textPrimary,
                  ),
                ),
              ),
          ],
          onChanged: (v) {
            setState(() => update(v));
            _load();
          },
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    ref.listen(knowledgeRevisionProvider, (_, _) => _load());
    final isDark = Theme.of(context).brightness == Brightness.dark;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 12, 16, 10),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              TextField(
                controller: _query,
                onChanged: (_) => _search(),
                style: TextStyle(
                  fontSize: TypographyTokens.body,
                  color: AppTheme.textPrimary,
                ),
                decoration: InputDecoration(
                  hintText: context.l10n.librarySearchHint,
                  hintStyle: TextStyle(
                    fontSize: TypographyTokens.secondary,
                    color: AppTheme.textTertiary,
                  ),
                  prefixIcon: Icon(
                    Icons.search,
                    color: AppTheme.textTertiary,
                    size: DesignTokens.icon,
                  ),
                  isDense: true,
                  filled: true,
                  fillColor: AppTheme.surface1,
                  contentPadding: const EdgeInsets.symmetric(
                    horizontal: 12,
                    vertical: 10,
                  ),
                  border: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(10),
                    borderSide: DesignTokens.hairlineSide(isDark),
                  ),
                  enabledBorder: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(10),
                    borderSide: DesignTokens.hairlineSide(isDark),
                  ),
                  focusedBorder: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(10),
                    borderSide: BorderSide(
                      color: AppTheme.accentPrimary,
                      width: 1.2,
                    ),
                  ),
                  suffixIcon: _query.text.isNotEmpty
                      ? IconButton(
                          tooltip: context.l10n.clearSearch,
                          icon: Icon(
                            Icons.clear,
                            color: AppTheme.textTertiary,
                            size: DesignTokens.icon,
                          ),
                          onPressed: () {
                            _query.clear();
                            _debounce?.cancel();
                            _load();
                          },
                        )
                      : null,
                ),
              ),
              const SizedBox(height: 10),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  _filter(context.l10n.libraryArea, _area, {
                    'imported': context.l10n.libraryImported,
                    'insight': context.l10n.libraryInsight,
                    'network': context.l10n.libraryNetwork,
                  }, (v) => _area = v),
                  _filter(context.l10n.libraryKind, _kind, {
                    'source': libraryKindLabel(context, 'source'),
                    'note': libraryKindLabel(context, 'note'),
                    'method': libraryKindLabel(context, 'method'),
                    'case': libraryKindLabel(context, 'case'),
                    'principle': libraryKindLabel(context, 'principle'),
                    'topic': libraryKindLabel(context, 'topic'),
                    'person': libraryKindLabel(context, 'person'),
                    'project': libraryKindLabel(context, 'project'),
                  }, (v) => _kind = v),
                  _filter(
                    context.l10n.libraryReadingState,
                    _state,
                    readingLabels(context),
                    (v) => _state = v,
                  ),
                  OutlinedButton.icon(
                    icon: const Icon(Icons.tag, size: 16),
                    label: Text(
                      ref.watch(wikiLibraryTagProvider) ?? context.l10n.tags,
                    ),
                    onPressed: _chooseTag,
                  ),
                ],
              ),
            ],
          ),
        ),
        if (_busy) const LinearProgressIndicator(),
        if (_error != null)
          AppErrorMessage(action: context.l10n.load, error: _error!),
        Expanded(
          child: ListView.builder(
            padding: const EdgeInsets.fromLTRB(16, 4, 16, 16),
            itemCount: _items.length + 1,
            itemBuilder: (context, index) {
              if (index == _items.length) {
                return _more
                    ? Center(
                        child: TextButton(
                          onPressed: _busy ? null : () => _load(more: true),
                          child: Text(context.l10n.loadMore),
                        ),
                      )
                    : Padding(
                        padding: const EdgeInsets.all(16),
                        child: Center(
                          child: Text(
                            _items.isEmpty
                                ? context.l10n.libraryNoMatch
                                : context.l10n.libraryAllShown,
                            style: TextStyle(color: AppTheme.textTertiary),
                          ),
                        ),
                      );
              }
              final p = _items[index];
              return _LibraryCard(
                entry: p,
                onTap: () => openWikiTab(
                  ref,
                  PageTabEntry(slug: p.slug, title: p.title),
                ),
              );
            },
          ),
        ),
      ],
    );
  }
}

class KnowledgeBatchReview extends ConsumerStatefulWidget {
  final List<api.KnowledgeProposal> proposals;
  final Widget Function(api.KnowledgeProposal) preview;
  const KnowledgeBatchReview({
    super.key,
    required this.proposals,
    required this.preview,
  });
  @override
  ConsumerState<KnowledgeBatchReview> createState() => _BatchState();
}

class _BatchState extends ConsumerState<KnowledgeBatchReview> {
  final Set<String> _selected = {};
  bool _busy = false;
  List<api.BatchReviewResult> _results = [];
  Map<String, String> _resultTitles = {};
  Object? _failure;
  bool _lastAccept = true;
  Future<void> _resolve(bool accept) async {
    final titles = {for (final p in widget.proposals) p.id: p.title};
    setState(() {
      _busy = true;
      _failure = null;
      _lastAccept = accept;
      _results = [];
    });
    try {
      final results = await ref
          .read(knowledgeRepositoryProvider)
          .resolveBatch(_selected.toList(), accept);
      if (mounted) {
        setState(() {
          _selected.removeAll(results.where((r) => r.success).map((r) => r.id));
          _results = results;
          _resultTitles = titles;
        });
        notifyKnowledgeChanged(ref);
      }
    } catch (e) {
      if (mounted) setState(() => _failure = e);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) => Material(
    color: AppTheme.surface1,
    shape: RoundedRectangleBorder(
      borderRadius: BorderRadius.circular(10),
      side: BorderSide(color: AppTheme.surface3),
    ),
    clipBehavior: Clip.antiAlias,
    child: Theme(
      data: Theme.of(context).copyWith(dividerColor: Colors.transparent),
      child: ExpansionTile(
        tilePadding: const EdgeInsets.symmetric(horizontal: 14, vertical: 2),
        childrenPadding: const EdgeInsets.fromLTRB(14, 0, 14, 14),
        leading: Container(
          padding: const EdgeInsets.all(6),
          decoration: BoxDecoration(
            color: AppTheme.accentPrimary.withValues(alpha: 0.12),
            borderRadius: BorderRadius.circular(7),
          ),
          child: Icon(
            Icons.checklist_rounded,
            size: 16,
            color: AppTheme.accentInk,
          ),
        ),
        title: Text(
          context.l10n.knowledgeBatchTitle,
          style: const TextStyle(fontSize: 13, fontWeight: FontWeight.w600),
        ),
        subtitle: Text(
          context.l10n.knowledgeBatchHelp,
          style: TextStyle(fontSize: 12, color: AppTheme.textSecondary),
        ),
        children: [
          for (final p in widget.proposals.where(
            (p) =>
                p.pageId != null && p.baseHash != null && p.status == 'pending',
          ))
            Column(
              children: [
                CheckboxListTile(
                  contentPadding: EdgeInsets.zero,
                  title: Text(p.title),
                  value: _selected.contains(p.id),
                  onChanged: _busy
                      ? null
                      : (v) => setState(() {
                          if (v == true && _selected.length < 20) {
                            _selected.add(p.id);
                          } else {
                            _selected.remove(p.id);
                          }
                        }),
                ),
                ExpansionTile(
                  tilePadding: EdgeInsets.zero,
                  title: Text(
                    context.l10n.knowledgeViewRevision,
                    style: TextStyle(
                      fontSize: 12,
                      color: AppTheme.textSecondary,
                    ),
                  ),
                  children: [widget.preview(p)],
                ),
              ],
            ),
          const SizedBox(height: 6),
          Align(
            alignment: Alignment.centerLeft,
            child: Wrap(
              spacing: 8,
              runSpacing: 6,
              children: [
                FilledButton(
                  onPressed: _busy || _selected.isEmpty
                      ? null
                      : () => _resolve(true),
                  child: Text(
                    context.l10n.knowledgeAcceptCount(_selected.length),
                  ),
                ),
                TextButton(
                  onPressed: _busy || _selected.isEmpty
                      ? null
                      : () => _resolve(false),
                  child: Text(context.l10n.knowledgeRejectSelected),
                ),
              ],
            ),
          ),
          if (_busy)
            const Padding(
              padding: EdgeInsets.only(top: 8),
              child: LinearProgressIndicator(),
            ),
          if (_failure != null)
            AppErrorMessage(action: context.l10n.save, error: _failure!),
          for (final result in _results)
            ListTile(
              contentPadding: EdgeInsets.zero,
              title: Text(_resultTitles[result.id] ?? result.id),
              subtitle: result.success
                  ? Text(
                      _lastAccept
                          ? context.l10n.knowledgeAccepted
                          : context.l10n.knowledgeRejected,
                    )
                  : AppErrorMessage(
                      action: context.l10n.save,
                      error: result.detail,
                    ),
            ),
        ],
      ),
    ),
  );
}

/// 知识库首页列表的单个知识页卡片。
///
/// 替代原裸 ListTile：带圆角边框 / 表面底、左侧类型徽标（kind 首字 + 色）、
/// 标题加粗单行、摘要灰字两行、右上角阅读状态 chip，整卡可点。
class _LibraryCard extends StatelessWidget {
  final api.LibraryEntry entry;
  final VoidCallback onTap;

  const _LibraryCard({required this.entry, required this.onTap});

  /// 类型中文名（与其它界面 kindLabel 对齐，仅本列表用到的子集）。
  /// 阅读状态对应颜色：待读=强调、已读=中性、值得使用/已采用=成功、归档=灰。
  Color _readingColor() {
    switch (entry.readingState) {
      case 'valuable':
      case 'adopted':
        return AppTheme.success;
      case 'read':
        return AppTheme.textSecondary;
      case 'archived':
        return AppTheme.textTertiary;
      case 'unread':
      default:
        return AppTheme.accentPrimary;
    }
  }

  @override
  Widget build(BuildContext context) {
    final kindLabel = libraryKindLabel(context, entry.kind);
    final readingLabel =
        readingLabels(context)[entry.readingState] ?? entry.readingState;
    final isDark = Theme.of(context).brightness == Brightness.dark;
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Material(
        color: AppTheme.surface1,
        borderRadius: BorderRadius.circular(10),
        child: InkWell(
          onTap: onTap,
          borderRadius: BorderRadius.circular(10),
          hoverColor: AppTheme.surface2,
          child: Container(
            padding: const EdgeInsets.fromLTRB(14, 11, 14, 11),
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(10),
              border: DesignTokens.hairlineBorder(isDark),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                // 标题行：类型 chip + 标题 + 阅读状态 chip 同行，省一行纵向空间。
                Row(
                  children: [
                    Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 7,
                        vertical: 3,
                      ),
                      decoration: BoxDecoration(
                        color: AppTheme.accentMuted.withValues(alpha: 0.16),
                        borderRadius: BorderRadius.circular(6),
                        border: Border.all(
                          color: AppTheme.accentMuted.withValues(alpha: 0.4),
                        ),
                      ),
                      child: Text(
                        kindLabel,
                        style: TextStyle(
                          fontSize: 11,
                          fontWeight: FontWeight.w600,
                          color: AppTheme.accentPrimary,
                        ),
                      ),
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        entry.title,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          fontSize: 14,
                          fontWeight: FontWeight.w600,
                          height: 1.3,
                          color: AppTheme.textPrimary,
                        ),
                      ),
                    ),
                    const SizedBox(width: 8),
                    Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 7,
                        vertical: 3,
                      ),
                      decoration: BoxDecoration(
                        color: _readingColor().withValues(alpha: 0.14),
                        borderRadius: BorderRadius.circular(20),
                      ),
                      child: Text(
                        readingLabel,
                        style: TextStyle(
                          fontSize: 11,
                          fontWeight: FontWeight.w500,
                          color: _readingColor(),
                        ),
                      ),
                    ),
                  ],
                ),
                if (_cleanLibrarySnippet(entry.summary).isNotEmpty) ...[
                  const SizedBox(height: 6),
                  Text(
                    _cleanLibrarySnippet(entry.summary),
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 12,
                      height: 1.45,
                      color: AppTheme.textSecondary,
                    ),
                  ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}
