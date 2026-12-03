part of '../left_sidebar.dart';

//! 知识库最近页面 tab（State+条目）

/// 知识库最近页面列表；完整搜索、过滤和排序在右侧工作区完成。
class _WikiTab extends ConsumerStatefulWidget {
  const _WikiTab();

  @override
  ConsumerState<_WikiTab> createState() => _WikiTabState();
}

class _WikiTabState extends ConsumerState<_WikiTab> {
  @override
  Widget build(BuildContext context) {
    final pagesAsync = ref.watch(wikiPagesProvider);
    final selectedSlug = ref.watch(selectedWikiSlugProvider);

    return Column(
      children: [
        Expanded(
          child: pagesAsync.when(
            skipLoadingOnReload: true,
            data: (pages) {
              if (pages.isEmpty) {
                return _EmptyState(
                  icon: Icons.menu_book_outlined,
                  message: context.l10n.wikiEmptyHelp,
                );
              }

              // 只显示素材/人工/联系人项目，排除 AI 提炼的 insight 区（见
              // _isSidebarVisiblePage）；与对话 tab 统一取最近 20 条。
              final filtered =
                  pages
                      .where(
                        (page) =>
                            page.status != 'archived' &&
                            _isSidebarVisiblePage(page),
                      )
                      .toList()
                    ..sort((a, b) => b.updatedAt.compareTo(a.updatedAt));
              final recent = filtered.take(_kRecentVisiblePages).toList();

              // 孵化中（摘录闭环，提案 2026-10-19）独立置顶分组：导入后
              // 不入编不召回，必须有一个「待定论」库位，否则闭环走不动。
              // 纳入/丢弃（详见页动作）后随 opinion 非 null 自然离开此组。
              final incubating = filtered
                  .where((page) => isIncubatingPage(page.kind, page.opinion))
                  .toList();
              // 平铺列表：只按最近更新排序，不再按主题/来源分组（用户反馈分组
              // 没必要，反而割裂浏览）。
              return Column(
                children: [
                  // 结果数 + 排序
                  Padding(
                    padding: const EdgeInsets.fromLTRB(
                      AppTheme.space3,
                      0,
                      AppTheme.space2,
                      0,
                    ),
                    child: Row(
                      children: [
                        Text(
                          context.l10n.recentPageCount(recent.length),
                          style: TextStyle(
                            fontSize: 11,
                            color: AppTheme.textTertiary,
                          ),
                        ),
                        const Spacer(),
                        Text(
                          context.l10n.sortRecentlyUpdated,
                          style: TextStyle(
                            fontSize: 11,
                            color: AppTheme.textTertiary,
                          ),
                        ),
                      ],
                    ),
                  ),
                  Expanded(
                    child: ListView(
                      padding: const EdgeInsets.only(bottom: AppTheme.space1),
                      children: [
                        if (incubating.isNotEmpty) ...[
                          Padding(
                            padding: const EdgeInsets.fromLTRB(
                              AppTheme.space3,
                              AppTheme.space2,
                              AppTheme.space2,
                              AppTheme.space1,
                            ),
                            child: Row(
                              children: [
                                Icon(
                                  Icons.egg_outlined,
                                  size: DesignTokens.iconMicro,
                                  color: AppTheme.accentMuted,
                                ),
                                const SizedBox(width: 6),
                                Text(
                                  context.l10n.incubatingCount(
                                    incubating.length,
                                  ),
                                  style: TextStyle(
                                    fontSize: 11,
                                    fontWeight: FontWeight.w600,
                                    color: AppTheme.textSecondary,
                                  ),
                                ),
                              ],
                            ),
                          ),
                          for (final page in incubating)
                            _WikiPageItem(
                              page: page,
                              isSelected: page.slug == selectedSlug,
                              onTap: () {
                                openWikiPageTab(ref, page);
                                _closeModalDrawer(context);
                              },
                            ),
                          const _RejectedSourcesTile(),
                          const Divider(height: AppTheme.space3),
                        ],
                        for (final page in recent)
                          _WikiPageItem(
                            page: page,
                            isSelected: page.slug == selectedSlug,
                            onTap: () {
                              openWikiPageTab(ref, page);
                              _closeModalDrawer(context);
                            },
                          ),
                        const Divider(height: AppTheme.space3),
                        const _ArchivedPagesTile(
                          key: ValueKey('sidebar-archived-pages-tile'),
                        ),
                      ],
                    ),
                  ),
                ],
              );
            },
            // 加载通常亚秒级：静默占位，spinner 一闪反而显拖沓。
            loading: () => const SizedBox.expand(),
            error: (error, stack) => Center(
              child: Text(
                context.l10n.loadFailed,
                style: TextStyle(color: AppTheme.textSecondary),
              ),
            ),
          ),
        ),
      ],
    );
  }
}

/// 每种 kind 一个主题色：统一切换至 AppTheme.knowledgeColor 低饱和色谱
Color _kindColor(String kind) => AppTheme.knowledgeColor(kind);

String _cleanSnippet(String text) {
  return text
      .replaceAll(RegExp(r'!\[.*?\](\(.*?\)|\[.*?\])?'), '')
      .replaceAll(RegExp(r'\[(.*?)\](\(.*?\)|\[.*?\])?'), r'$1')
      .replaceAll(RegExp(r'#+\s*'), '')
      .replaceAll(RegExp(r'(\*\*|__|\*|_|`)'), '')
      .trim();
}

/// kind 色点 + 首字徽标：与分组标题同色的条目级视觉锚点
class _KindBadge extends StatelessWidget {
  final String kind;
  final String label;

  const _KindBadge({required this.kind, required this.label});

  @override
  Widget build(BuildContext context) {
    final color = _kindColor(kind);
    return Container(
      width: 20,
      height: 20,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: color.withValues(alpha: 0.16),
        borderRadius: BorderRadius.circular(6),
        border: Border.all(color: color.withValues(alpha: 0.4)),
      ),
      child: Text(
        label.characters.first,
        style: TextStyle(
          fontSize: TypographyTokens.micro,
          fontWeight: FontWeight.w700,
          color: color,
        ),
      ),
    );
  }
}

class _WikiPageItem extends StatelessWidget {
  final WikiPageMeta page;
  final bool isSelected;
  final VoidCallback onTap;

  const _WikiPageItem({
    required this.page,
    required this.isSelected,
    required this.onTap,
  });

  @override
  Widget build(BuildContext context) {
    return AppPressable(
      scaleOnPress: 0.985,
      duration: const Duration(milliseconds: 120),
      child: Material(
        color: isSelected ? AppTheme.surface2 : Colors.transparent,
        child: InkWell(
          onTap: onTap,
          child: Container(
            padding: const EdgeInsets.all(AppTheme.space3),
            decoration: BoxDecoration(
              border: Border(
                left: BorderSide(
                  color: isSelected
                      ? AppTheme.accentPrimary
                      : Colors.transparent,
                  width: 3,
                ),
              ),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    // kind 色点徽标：与分组标题同色，形成双重视觉索引
                    Padding(
                      padding: const EdgeInsets.only(right: AppTheme.space2),
                      child: _KindBadge(
                        kind: page.kind,
                        label: context.pageKindLabel(page.kind),
                      ),
                    ),
                    Expanded(
                      child: Text(
                        page.title,
                        style: TextStyle(
                          color: AppTheme.textPrimary,
                          fontSize: 14,
                          fontWeight: isSelected
                              ? FontWeight.w600
                              : FontWeight.w500,
                        ),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                      ),
                    ),
                    const SizedBox(width: AppTheme.space2),
                    if (page.sourceUrl != null)
                      Padding(
                        padding: const EdgeInsets.only(right: 4),
                        child: Icon(
                          page.isLocalPath ? Icons.folder_outlined : Icons.link,
                          size: DesignTokens.iconMicro,
                          color: AppTheme.textTertiary,
                        ),
                      ),
                    Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 6,
                        vertical: 2,
                      ),
                      decoration: BoxDecoration(
                        color: AppTheme.accentPrimary.withValues(alpha: 0.12),
                        borderRadius: BorderRadius.circular(
                          AppTheme.radiusFull,
                        ),
                      ),
                      child: Text(
                        context.l10n.evidenceCount(page.evidenceCount),
                        style: TextStyle(
                          fontSize: TypographyTokens.micro,
                          color: AppTheme.accentPrimary,
                        ),
                      ),
                    ),
                  ],
                ),
                if (_cleanSnippet(page.summary).isNotEmpty) ...[
                  const SizedBox(height: AppTheme.space1),
                  Text(
                    _cleanSnippet(page.summary),
                    style: TextStyle(
                      color: AppTheme.textSecondary,
                      fontSize: 12,
                    ),
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                  ),
                ],
                const SizedBox(height: AppTheme.space1),
                Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Expanded(
                      child: Wrap(
                        spacing: 6,
                        runSpacing: 2,
                        children: [
                          for (final tag in page.tags.take(3))
                            Text(
                              '#$tag',
                              style: TextStyle(
                                fontSize: TypographyTokens.micro,
                                color: AppTheme.accentMuted,
                              ),
                            ),
                          if (page.tags.length > 3)
                            Text(
                              '+${page.tags.length - 3}',
                              style: TextStyle(
                                fontSize: TypographyTokens.micro,
                                color: AppTheme.textTertiary,
                              ),
                            ),
                        ],
                      ),
                    ),
                    const SizedBox(width: AppTheme.space2),
                    Text(
                      prettyTime(page.updatedAt, strings: context.l10n),
                      style: TextStyle(
                        fontSize: TypographyTokens.micro,
                        color: AppTheme.textTertiary,
                      ),
                    ),
                  ],
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
