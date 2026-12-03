part of '../left_sidebar.dart';

//! 空态/回顾导航/拒绝来源折叠

//! 目标域左栏（「长程目标与航向」工作台）在 goal_view.dart 的
//! GoalWorkbenchPanel，不在此文件。

class _EmptyState extends StatelessWidget {
  final IconData icon;
  final String message;

  const _EmptyState({required this.icon, required this.message});

  @override
  Widget build(BuildContext context) {
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(AppTheme.space6),
        child: Column(
          mainAxisAlignment: MainAxisAlignment.center,
          children: [
            Icon(icon, size: 48, color: AppTheme.textTertiary),
            const SizedBox(height: AppTheme.space3),
            Text(
              message,
              textAlign: TextAlign.center,
              style: TextStyle(
                color: AppTheme.textSecondary,
                fontSize: TypographyTokens.body,
                height: 1.5,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// 待办 tab：手写待办视图（列表按进行中/已完成分组）

/// 「已否定」折叠区（负知识一等公民，提案 2026-10-19）：身份 + 否定原因
/// 只读列表，懒加载（展开才查询）。与孵化分组同色系，不放主列表。
class _RejectedSourcesTile extends ConsumerStatefulWidget {
  const _RejectedSourcesTile();

  @override
  ConsumerState<_RejectedSourcesTile> createState() =>
      _RejectedSourcesTileState();
}

class _RejectedSourcesTileState extends ConsumerState<_RejectedSourcesTile> {
  Future<List<api.RejectedSourceRow>>? _future;

  @override
  Widget build(BuildContext context) {
    return Theme(
      data: Theme.of(context).copyWith(dividerColor: Colors.transparent),
      child: ExpansionTile(
        tilePadding: const EdgeInsets.symmetric(horizontal: AppTheme.space3),
        childrenPadding: const EdgeInsets.only(
          left: AppTheme.space4,
          right: AppTheme.space2,
          bottom: AppTheme.space1,
        ),
        iconColor: AppTheme.textTertiary,
        collapsedIconColor: AppTheme.textTertiary,
        title: Row(
          children: [
            Icon(Icons.block_outlined, size: 13, color: AppTheme.textTertiary),
            const SizedBox(width: 6),
            Text(
              context.l10n.rejectedSources,
              style: TextStyle(
                fontSize: 11,
                fontWeight: FontWeight.w600,
                color: AppTheme.textTertiary,
              ),
            ),
          ],
        ),
        onExpansionChanged: (open) {
          if (open && _future == null) {
            setState(() {
              _future = ref.read(knowledgeRepositoryProvider).rejectedSources();
            });
          }
        },
        children: [
          FutureBuilder<List<api.RejectedSourceRow>>(
            future: _future,
            builder: (context, snap) {
              if (snap.connectionState != ConnectionState.done) {
                return const Padding(
                  padding: EdgeInsets.all(AppTheme.space2),
                  child: SizedBox(
                    width: 14,
                    height: 14,
                    child: CircularProgressIndicator(strokeWidth: 2),
                  ),
                );
              }
              final rows = snap.data ?? const [];
              if (rows.isEmpty) {
                return Padding(
                  padding: const EdgeInsets.symmetric(
                    vertical: AppTheme.space1,
                  ),
                  child: Text(
                    context.l10n.noRejectedSources,
                    style: TextStyle(
                      fontSize: 11,
                      color: AppTheme.textTertiary,
                    ),
                  ),
                );
              }
              return Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  for (final row in rows)
                    Padding(
                      padding: const EdgeInsets.only(bottom: AppTheme.space1),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            row.title ?? row.identity,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(
                              fontSize: 12,
                              color: AppTheme.textSecondary,
                            ),
                          ),
                          if (row.rejectReason.isNotEmpty)
                            Text(
                              row.rejectReason,
                              maxLines: 2,
                              overflow: TextOverflow.ellipsis,
                              style: TextStyle(
                                fontSize: 11,
                                color: AppTheme.textTertiary,
                              ),
                            ),
                        ],
                      ),
                    ),
                ],
              );
            },
          ),
        ],
      ),
    );
  }
}

/// 「已归档页面」折叠区：独立查询 SQL（不受主列表 500 条限制，仅展开时查询，
/// 且自动排除 `opinion = 'reject'` 负知识）。支持点击打开查看或直接取消归档。
class _ArchivedPagesTile extends ConsumerStatefulWidget {
  const _ArchivedPagesTile({super.key});

  @override
  ConsumerState<_ArchivedPagesTile> createState() => _ArchivedPagesTileState();
}

class _ArchivedPagesTileState extends ConsumerState<_ArchivedPagesTile> {
  bool _expanded = false;
  final Set<String> _restoringSlugs = {};

  Future<void> _restore(WikiPageMeta page) async {
    if (_restoringSlugs.contains(page.slug)) return;
    setState(() => _restoringSlugs.add(page.slug));
    try {
      final repo = ref.read(storageRepositoryProvider) as RustBridgeRepository;
      await repo.unarchiveWikiPage(slug: page.slug);
      ref.invalidate(archivedWikiPagesProvider);
      ref.invalidate(wikiPagesProvider);
      ref.invalidate(wikiPageProvider(page.slug));
    } finally {
      if (mounted) setState(() => _restoringSlugs.remove(page.slug));
    }
  }

  @override
  Widget build(BuildContext context) {
    final archivedAsync = _expanded
        ? ref.watch(archivedWikiPagesProvider)
        : null;
    final selectedSlug = ref.watch(selectedWikiSlugProvider);
    return Theme(
      data: Theme.of(context).copyWith(dividerColor: Colors.transparent),
      child: ExpansionTile(
        tilePadding: const EdgeInsets.symmetric(horizontal: AppTheme.space3),
        childrenPadding: const EdgeInsets.only(
          left: AppTheme.space2,
          right: AppTheme.space1,
          bottom: AppTheme.space2,
        ),
        iconColor: AppTheme.textTertiary,
        collapsedIconColor: AppTheme.textTertiary,
        title: Row(
          children: [
            Icon(
              Icons.inventory_2_outlined,
              size: 13,
              color: AppTheme.textTertiary,
            ),
            const SizedBox(width: 6),
            Text(
              context.l10n.archivedWikiPages,
              style: TextStyle(
                fontSize: 11,
                fontWeight: FontWeight.w600,
                color: AppTheme.textTertiary,
              ),
            ),
          ],
        ),
        onExpansionChanged: (open) {
          setState(() => _expanded = open);
        },
        children: [
          if (archivedAsync == null)
            const SizedBox.shrink()
          else
            archivedAsync.when(
              skipLoadingOnReload: true,
              loading: () => const Padding(
                padding: EdgeInsets.all(AppTheme.space2),
                child: SizedBox(
                  width: 14,
                  height: 14,
                  child: CircularProgressIndicator(strokeWidth: 2),
                ),
              ),
              error: (_, _) => Padding(
                padding: const EdgeInsets.symmetric(vertical: AppTheme.space1),
                child: Text(
                  context.l10n.loadFailed,
                  style: TextStyle(fontSize: 11, color: AppTheme.textTertiary),
                ),
              ),
              data: (pages) {
                if (pages.isEmpty) {
                  return Padding(
                    padding: const EdgeInsets.symmetric(
                      vertical: AppTheme.space1,
                    ),
                    child: Text(
                      context.l10n.noArchivedWikiPages,
                      style: TextStyle(
                        fontSize: 11,
                        color: AppTheme.textTertiary,
                      ),
                    ),
                  );
                }
                return Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    for (final page in pages)
                      _ArchivedWikiPageRow(
                        page: page,
                        isSelected: page.slug == selectedSlug,
                        restoring: _restoringSlugs.contains(page.slug),
                        onTap: () {
                          openWikiPageTab(ref, page);
                          _closeModalDrawer(context);
                        },
                        onRestore: () => _restore(page),
                      ),
                  ],
                );
              },
            ),
        ],
      ),
    );
  }
}

class _ArchivedWikiPageRow extends StatelessWidget {
  final WikiPageMeta page;
  final bool isSelected;
  final bool restoring;
  final VoidCallback onTap;
  final VoidCallback onRestore;

  const _ArchivedWikiPageRow({
    required this.page,
    required this.isSelected,
    required this.restoring,
    required this.onTap,
    required this.onRestore,
  });

  @override
  Widget build(BuildContext context) {
    final kindLabel = context.pageKindLabel(page.kind);
    return Padding(
      padding: const EdgeInsets.symmetric(
        horizontal: AppTheme.space1,
        vertical: 1,
      ),
      child: Material(
        color: isSelected
            ? AppTheme.accentPrimary.withValues(alpha: 0.10)
            : Colors.transparent,
        borderRadius: BorderRadius.circular(AppTheme.radiusSmall),
        child: InkWell(
          borderRadius: BorderRadius.circular(AppTheme.radiusSmall),
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(
              horizontal: AppTheme.space2,
              vertical: 6,
            ),
            child: Row(
              children: [
                _KindBadge(kind: page.kind, label: kindLabel),
                const SizedBox(width: AppTheme.space2),
                Expanded(
                  child: Text(
                    page.title,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 12,
                      color: AppTheme.textSecondary,
                      fontWeight: isSelected
                          ? FontWeight.w600
                          : FontWeight.normal,
                    ),
                  ),
                ),
                IconButton(
                  tooltip: context.l10n.wikiUnarchivePage,
                  visualDensity: VisualDensity.compact,
                  padding: EdgeInsets.zero,
                  constraints: const BoxConstraints(minWidth: 24, minHeight: 24),
                  onPressed: restoring ? null : onRestore,
                  icon: restoring
                      ? const SizedBox(
                          width: 12,
                          height: 12,
                          child: CircularProgressIndicator(strokeWidth: 1.5),
                        )
                      : Icon(
                          Icons.unarchive_outlined,
                          size: 14,
                          color: AppTheme.textTertiary,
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
