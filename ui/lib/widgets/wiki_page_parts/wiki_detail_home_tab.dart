part of '../wiki_page_detail_view.dart';

//! 首页 tab、维护入口、tab 栏与页面 tab 体。

class _HomeTab extends ConsumerWidget {
  const _HomeTab();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    return const Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: EdgeInsets.fromLTRB(16, 12, 16, 0),
          child: _MaintenanceEntry(),
        ),
        WikiLibraryStatsCard(),
        Expanded(child: _WikiBrowseTab()),
      ],
    );
  }
}

/// 首页的「知识审阅」入口卡：显示全局待办数量（待确认修改 + 来源检查），
/// 点击打开审阅对话框。只在首页出现，不进入单个知识页。
class _MaintenanceEntry extends ConsumerWidget {
  const _MaintenanceEntry();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final proposals = ref.watch(knowledgeProposalsProvider);
    final issues = ref.watch(knowledgeIssuesProvider);
    final isDark = Theme.of(context).brightness == Brightness.dark;
    // 待办数 = 待确认的修改 + 待核对的来源/内容检查项。
    final pendingCount =
        (proposals.value?.where((p) => p.status == 'pending').length ?? 0) +
        (issues.value?.length ?? 0);

    return Material(
      color: AppTheme.surface1,
      borderRadius: BorderRadius.circular(10),
      child: InkWell(
        onTap: () => showKnowledgeMaintenance(context),
        borderRadius: BorderRadius.circular(10),
        hoverColor: AppTheme.surface2,
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(10),
            border: DesignTokens.hairlineBorder(isDark),
          ),
          child: Row(
            children: [
              Container(
                width: 28,
                height: 28,
                decoration: BoxDecoration(
                  color:
                      (pendingCount > 0
                              ? AppTheme.accentPrimary
                              : AppTheme.textTertiary)
                          .withValues(alpha: 0.12),
                  borderRadius: BorderRadius.circular(8),
                ),
                child: Icon(
                  Icons.fact_check_outlined,
                  size: DesignTokens.icon,
                  color: pendingCount > 0
                      ? AppTheme.accentInk
                      : AppTheme.textTertiary,
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: Text(
                  context.l10n.knowledgeReview,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    fontSize: TypographyTokens.body,
                    fontWeight: FontWeight.w600,
                    color: AppTheme.textPrimary,
                  ),
                ),
              ),
              if (pendingCount > 0)
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 7,
                    vertical: 2,
                  ),
                  decoration: BoxDecoration(
                    color: AppTheme.accentPrimary,
                    borderRadius: BorderRadius.circular(20),
                  ),
                  child: Text(
                    '$pendingCount',
                    style: TextStyle(
                      fontSize: TypographyTokens.micro,
                      fontWeight: FontWeight.w700,
                      color: AppTheme.surface0,
                      fontFeatures: const [FontFeature.tabularFigures()],
                    ),
                  ),
                )
              else
                Text(
                  context.l10n.noPendingWork,
                  style: TextStyle(
                    fontSize: TypographyTokens.secondary,
                    color: AppTheme.textTertiary,
                  ),
                ),
              const SizedBox(width: 4),
              Icon(
                Icons.chevron_right,
                size: DesignTokens.icon,
                color: AppTheme.textTertiary,
              ),
            ],
          ),
        ),
      ),
    );
  }
}

String _wikiTabTitle(BuildContext context, WikiTabEntry tab) => switch (tab) {
  ImportTabEntry() => context.l10n.wikiHome,
  TweetTabEntry(:final fetch) => context.l10n.wikiPostTab(fetch.tweetId),
  _ => tab.title,
};

TabbedViewThemeData _buildWikiTabbedViewTheme(BuildContext context) {
  final tabRadius = BorderRadius.circular(AppTheme.radiusMedium);
  return TabbedViewThemeData(
    tabsArea: TabsAreaThemeData(
      color: AppTheme.surface1,
      padding: const EdgeInsets.fromLTRB(
        AppTheme.space3,
        5,
        AppTheme.space3,
        5,
      ),
      initialGap: 0,
      middleGap: 6,
      minimalFinalGap: 8,
      crossAxisFit: TabsAreaCrossAxisFit.all,
      tabHeaderExtentBehavior: TabHeaderExtentBehavior.uniform,
      buttonColor: AppTheme.textSecondary,
      hoveredButtonColor: AppTheme.textPrimary,
      buttonPadding: const EdgeInsets.all(5),
      buttonIconSize: 16,
      hoveredButtonBackground: BoxDecoration(
        color: AppTheme.surface3,
        borderRadius: BorderRadius.circular(6),
      ),
      dropColor: AppTheme.accentPrimary.withValues(alpha: 0.45),
    ),
    tab: TabThemeData(
      maxMainSize: 185,
      maxLines: 1,
      textStyle: TextStyle(
        fontSize: TypographyTokens.secondary,
        fontWeight: FontWeight.w400,
        color: AppTheme.textSecondary,
      ),
      padding: const EdgeInsets.fromLTRB(12, 6, 6, 6),
      paddingWithoutButton: const EdgeInsets.fromLTRB(12, 6, 12, 6),
      buttonsOffset: 4,
      buttonIconSize: 14,
      buttonPadding: const EdgeInsets.all(4),
      closeIcon: IconProvider.data(Icons.close),
      buttonColor: AppTheme.textSecondary,
      hoveredButtonColor: AppTheme.textPrimary,
      disabledButtonColor: AppTheme.textSecondary.withValues(alpha: 0.45),
      hoveredButtonBackground: BoxDecoration(
        color: AppTheme.surface3.withValues(alpha: 0.8),
        borderRadius: BorderRadius.circular(AppTheme.radiusSmall),
      ),
      draggingDecoration: BoxDecoration(
        color: AppTheme.surface2,
        borderRadius: tabRadius,
      ),
      selectedStatus: TabStatusThemeData(fontColor: AppTheme.textPrimary),
      hoveredStatus: TabStatusThemeData(fontColor: AppTheme.textPrimary),
      decorationBuilder: ({required tabBarPosition, required styleContext}) {
        final color = switch (styleContext.status) {
          TabStatus.selected => AppTheme.surface3,
          TabStatus.hovered => AppTheme.surface2,
          TabStatus.unselected => Colors.transparent,
        };
        return TabDecoration(color: color, borderRadius: tabRadius);
      },
    ),
    menu: TabbedViewMenuThemeData(
      style: fm.MenuStyle(
        backgroundColor: WidgetStatePropertyAll(AppTheme.surface2),
        surfaceTintColor: const WidgetStatePropertyAll(Colors.transparent),
        elevation: const WidgetStatePropertyAll(8),
        padding: const WidgetStatePropertyAll(
          EdgeInsets.symmetric(vertical: 4),
        ),
        shape: WidgetStatePropertyAll(
          RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(AppTheme.radiusMedium),
            side: BorderSide(color: AppTheme.boundaryColor),
          ),
        ),
      ),
      menuItemStyle: fm.ButtonStyle(
        foregroundColor: WidgetStatePropertyAll(AppTheme.textPrimary),
        overlayColor: WidgetStateProperty.resolveWith((states) {
          if (states.contains(WidgetState.pressed)) {
            return AppTheme.surface4;
          }
          if (states.contains(WidgetState.hovered) ||
              states.contains(WidgetState.focused)) {
            return AppTheme.surface3;
          }
          return Colors.transparent;
        }),
        padding: const WidgetStatePropertyAll(
          EdgeInsets.symmetric(horizontal: 12, vertical: 8),
        ),
      ),
      textStyle: TextStyle(
        fontSize: TypographyTokens.secondary,
        color: AppTheme.textPrimary,
      ),
      maxWidth: 280,
      maxHeight: 360,
      ellipsisOverflowText: true,
      menuIcon: IconProvider.data(Icons.more_horiz_rounded),
    ),
  )..divider = BorderSide(color: AppTheme.surface3, width: 1);
}

void _reorderWikiTabs(
  WidgetRef ref,
  WikiTabEntry moved,
  WikiTabEntry? target,
) {
  if (!moved.closable) return;
  final tabs = [...ref.read(wikiOpenTabsProvider)];
  final oldIndex = tabs.indexWhere((t) => t.id == moved.id);
  if (oldIndex < 0) return;
  tabs.removeAt(oldIndex);
  var newIndex = target == null
      ? tabs.length
      : tabs.indexWhere((t) => t.id == target.id);
  if (newIndex < 0) {
    newIndex = tabs.length;
  }
  // 固定「首页」在首位，不允许拖拽到它前面。
  final minIndex = tabs.isNotEmpty && !tabs.first.closable ? 1 : 0;
  tabs.insert(newIndex.clamp(minIndex, tabs.length), moved);
  ref.read(wikiOpenTabsProvider.notifier).set(tabs);
}

/// 关闭 tab；若有未保存的编辑（§6.3），先弹确认再关（v1.5：三档）。
Future<void> _closeWikiTabWithConfirm(
  BuildContext context,
  WidgetRef ref,
  WikiTabEntry tab,
) async {
  final slug = switch (tab) {
    PageTabEntry(:final slug) => slug,
    _ => null,
  };
  final dirty = slug != null && ref.read(wikiDirtyTabsProvider).contains(slug);
  if (!dirty) {
    closeWikiTab(ref, tab.id);
    return;
  }
  final action = await showDialog<String>(
    context: context,
    builder: (dialogContext) => AlertDialog(
      title: Text(dialogContext.l10n.wikiCloseConfirm),
      content: Text(dialogContext.l10n.wikiUnsavedChanges),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(dialogContext).pop('cancel'),
          child: Text(dialogContext.l10n.cancel),
        ),
        TextButton(
          onPressed: () => Navigator.of(dialogContext).pop('discard'),
          child: Text(dialogContext.l10n.wikiDiscardClose),
        ),
        FilledButton(
          onPressed: () => Navigator.of(dialogContext).pop('save'),
          child: Text(dialogContext.l10n.wikiSaveClose),
        ),
      ],
    ),
  );
  if (action == null || action == 'cancel') return;
  if (action == 'save') {
    // v1.5：先走页面注册的保存回调；保存失败/冲突取消则保持 tab 打开。
    final save = ref.read(wikiSaveCallbacksProvider)[slug];
    final ok = save == null ? false : await save();
    if (!ok) return;
  }
  ref
      .read(wikiDirtyTabsProvider.notifier)
      .update((set) => {...set}..remove(slug));
  closeWikiTab(ref, tab.id);
}

class _WikiTabTrailingActions extends StatelessWidget {
  final bool compact;

  const _WikiTabTrailingActions({required this.compact});

  @override
  Widget build(BuildContext context) {
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        const SizedBox(width: 4),
        Container(width: 1, height: 18, color: AppTheme.surface3),
        const SizedBox(width: 8),
        _TabBarActionButton(
          icon: Icons.link_outlined,
          label: context.l10n.wikiImportUrl,
          tooltip: context.l10n.wikiImportUrlHelp,
          compact: compact,
          onTap: () => openWikiImportDialog(context, urlMode: true),
        ),
        const SizedBox(width: 6),
        _TabBarActionButton(
          icon: Icons.notes_outlined,
          label: context.l10n.wikiCreateTopic,
          tooltip: context.l10n.wikiCreateTopicHelp,
          compact: compact,
          onTap: () => openCreateTopicDialog(context),
        ),
      ],
    );
  }
}

/// TabBar 右侧常驻全局动作按钮（网址导入 / 创建主题），切到任意知识页 tab 时仍可直接触发。
class _TabBarActionButton extends StatelessWidget {
  final IconData icon;
  final String label;
  final String tooltip;
  final bool compact;
  final VoidCallback onTap;

  const _TabBarActionButton({
    required this.icon,
    required this.label,
    required this.tooltip,
    required this.compact,
    required this.onTap,
  });

  @override
  Widget build(BuildContext context) {
    final isDark = Theme.of(context).brightness == Brightness.dark;
    return Tooltip(
      message: compact ? '$label · $tooltip' : tooltip,
      waitDuration: const Duration(milliseconds: 450),
      child: Material(
        color: AppTheme.surface2,
        borderRadius: BorderRadius.circular(8),
        child: InkWell(
          onTap: onTap,
          borderRadius: BorderRadius.circular(8),
          hoverColor: AppTheme.surface3,
          child: Container(
            height: 30,
            padding: EdgeInsets.symmetric(horizontal: compact ? 8 : 10),
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(8),
              border: DesignTokens.hairlineBorder(isDark),
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(
                  icon,
                  size: DesignTokens.iconMicro,
                  color: AppTheme.textSecondary,
                ),
                if (!compact) ...[
                  const SizedBox(width: 5),
                  Text(
                    label,
                    style: TextStyle(
                      fontSize: TypographyTokens.secondary,
                      fontWeight: FontWeight.w500,
                      color: AppTheme.textPrimary,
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

// ─────────────────────────────────────────────
// 页面详情 tab
// ─────────────────────────────────────────────
