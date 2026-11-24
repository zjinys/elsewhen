import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:url_launcher/url_launcher.dart';

import '../l10n/localization.dart';
import '../providers/scout_provider.dart';
import '../providers/wiki_provider.dart';
import '../theme/app_theme.dart';
import 'chat_companion_workspace.dart';

/// 打开伴随工作台中的外部情报透镜（Scout Lens）。
Future<void> showScoutLens(
  BuildContext context, {
  Map<String, dynamic>? initialData,
}) async {
  await showChatCompanion(
    context,
    id: 'scout',
    title: (context) => context.l10n.scoutTitle,
    builder: (context, embedded) => ScoutLensPanel(
      initialData: initialData,
      embedded: embedded,
    ),
  );
}

/// 伴随工作台中的情报透镜面板：在主对话侧边呈现外部市场与竞品信号，
/// 支持一键将信号引用进对话输入框、或跳转全屏情报工作台。
class ScoutLensPanel extends ConsumerWidget {
  final Map<String, dynamic>? initialData;
  final bool embedded;

  const ScoutLensPanel({
    super.key,
    this.initialData,
    this.embedded = false,
  });

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final dark = AppTheme.brightness == Brightness.dark;
    final items = (initialData?['items'] as List? ?? const [])
        .whereType<Map>()
        .toList();

    return Column(
      children: [
        // 头部导航与全屏联动行
        Container(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
          decoration: BoxDecoration(
            color: dark ? AppTheme.surface1 : AppTheme.surface2,
            border: Border(
              bottom: BorderSide(
                color: dark
                    ? AppTheme.surface3.withValues(alpha: 0.4)
                    : AppTheme.surface3.withValues(alpha: 0.7),
                width: 0.5,
              ),
            ),
          ),
          child: Row(
            children: [
              Icon(
                Icons.radar_outlined,
                size: 15,
                color: AppTheme.accentPrimary,
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  items.isNotEmpty
                      ? context.l10n.scoutBriefHighlights
                      : context.l10n.scoutTitle,
                  style: const TextStyle(
                    fontSize: 13,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              TextButton.icon(
                icon: const Icon(Icons.open_in_new, size: 13),
                label: Text(
                  context.l10n.scoutOpenFindings,
                  style: const TextStyle(fontSize: 12),
                ),
                style: TextButton.styleFrom(
                  visualDensity: VisualDensity.compact,
                  foregroundColor: AppTheme.accentPrimary,
                ),
                onPressed: () {
                  ref.read(sidebarTabProvider.notifier).set(SidebarTab.scout);
                },
              ),
            ],
          ),
        ),
        // 信号与情报流
        Expanded(
          child: items.isNotEmpty
              ? _buildCuratedSignals(context, ref, items, dark)
              : _buildGeneralFindings(context, ref, dark),
        ),
      ],
    );
  }

  Widget _buildCuratedSignals(
    BuildContext context,
    WidgetRef ref,
    List<Map> items,
    bool dark,
  ) {
    return ListView.separated(
      padding: const EdgeInsets.all(12),
      itemCount: items.length,
      separatorBuilder: (_, _) => const SizedBox(height: 10),
      itemBuilder: (context, index) {
        final item = items[index];
        final title = item['title']?.toString() ?? '';
        final summary = item['summary']?.toString() ?? '';
        final url = item['url']?.toString();
        final score = item['score'];

        return Container(
          padding: const EdgeInsets.all(12),
          decoration: BoxDecoration(
            color: dark ? AppTheme.surface2 : AppTheme.surface1,
            borderRadius: BorderRadius.circular(10),
            border: Border.all(
              color: dark
                  ? AppTheme.surface3.withValues(alpha: 0.5)
                  : AppTheme.surface3.withValues(alpha: 0.8),
              width: 0.5,
            ),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Expanded(
                    child: Text(
                      title,
                      style: const TextStyle(
                        fontSize: 13,
                        fontWeight: FontWeight.w600,
                        height: 1.35,
                      ),
                    ),
                  ),
                  if (score != null) ...[
                    const SizedBox(width: 6),
                    Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 6,
                        vertical: 2,
                      ),
                      decoration: BoxDecoration(
                        color: AppTheme.accentPrimary.withValues(
                          alpha: dark ? 0.2 : 0.12,
                        ),
                        borderRadius: BorderRadius.circular(4),
                      ),
                      child: Text(
                        '$score',
                        style: TextStyle(
                          fontSize: 10,
                          fontWeight: FontWeight.w600,
                          color: AppTheme.accentPrimary,
                        ),
                      ),
                    ),
                  ],
                ],
              ),
              if (summary.isNotEmpty) ...[
                const SizedBox(height: 6),
                Text(
                  summary,
                  style: TextStyle(
                    fontSize: 12,
                    height: 1.45,
                    color: AppTheme.textSecondary,
                  ),
                ),
              ],
              const SizedBox(height: 10),
              Row(
                mainAxisAlignment: MainAxisAlignment.end,
                children: [
                  if (url != null && url.isNotEmpty)
                    IconButton(
                      tooltip: url,
                      icon: const Icon(Icons.link, size: 15),
                      visualDensity: VisualDensity.compact,
                      color: AppTheme.textTertiary,
                      onPressed: () {
                        final uri = Uri.tryParse(url);
                        if (uri != null) launchUrl(uri);
                      },
                    ),
                  const SizedBox(width: 4),
                  TextButton.icon(
                    icon: const Icon(Icons.reply_outlined, size: 13),
                    label: Text(
                      context.l10n.discuss,
                      style: const TextStyle(fontSize: 11),
                    ),
                    style: TextButton.styleFrom(
                      visualDensity: VisualDensity.compact,
                      foregroundColor: AppTheme.accentPrimary,
                      padding: const EdgeInsets.symmetric(
                        horizontal: 8,
                        vertical: 4,
                      ),
                    ),
                    onPressed: () {
                      final quoteText = '围绕情报「$title」：$summary\n有哪些值得落地的动作？';
                      Clipboard.setData(ClipboardData(text: quoteText));
                      ScaffoldMessenger.of(context).showSnackBar(
                        SnackBar(
                          content: Text('已复制情报提问：「$title」'),
                          duration: const Duration(seconds: 2),
                        ),
                      );
                    },
                  ),
                ],
              ),
            ],
          ),
        );
      },
    );
  }

  Widget _buildGeneralFindings(
    BuildContext context,
    WidgetRef ref,
    bool dark,
  ) {
    final findingsAsync = ref.watch(scoutFindingsProvider);

    return findingsAsync.when(
      loading: () => const Center(child: CircularProgressIndicator()),
      error: (e, _) => Center(
        child: Padding(
          padding: const EdgeInsets.all(16),
          child: Text(
            context.errorMessage(context.l10n.scoutFindingDetailFailed, e),
            style: TextStyle(fontSize: 12, color: AppTheme.textSecondary),
          ),
        ),
      ),
      data: (findingsState) {
        if (findingsState.isEmpty) {
          return Center(
            child: Text(
              context.l10n.scoutEmpty,
              style: TextStyle(fontSize: 12, color: AppTheme.textTertiary),
            ),
          );
        }
        final items = findingsState.items;
        return ListView.separated(
          padding: const EdgeInsets.all(12),
          itemCount: items.length,
          separatorBuilder: (_, _) => const SizedBox(height: 8),
          itemBuilder: (context, index) {
            final f = items[index];
            return Container(
              padding: const EdgeInsets.all(10),
              decoration: BoxDecoration(
                color: dark ? AppTheme.surface2 : AppTheme.surface1,
                borderRadius: BorderRadius.circular(8),
                border: Border.all(
                  color: dark
                      ? AppTheme.surface3.withValues(alpha: 0.4)
                      : AppTheme.surface3.withValues(alpha: 0.7),
                  width: 0.5,
                ),
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    f.title,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(
                      fontSize: 12.5,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  if (f.subtitle != null && f.subtitle!.isNotEmpty) ...[
                    const SizedBox(height: 4),
                    Text(
                      f.subtitle!,
                      maxLines: 3,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        fontSize: 11.5,
                        color: AppTheme.textSecondary,
                        height: 1.4,
                      ),
                    ),
                  ],
                ],
              ),
            );
          },
        );
      },
    );
  }
}
