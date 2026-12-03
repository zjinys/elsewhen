import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../l10n/localization.dart';
import '../providers/wiki_provider.dart';
import '../theme/app_theme.dart';
import '../theme/design_tokens.dart';
import 'app_error_notice.dart';
import 'glass.dart';
import 'wiki_tag_input.dart';
import 'wiki_tag_policy.dart';

/// Same exact-tag navigation in page details and quick previews.
class WikiTagChip extends ConsumerWidget {
  const WikiTagChip({super.key, required this.tag, this.onSelected});

  final String tag;
  final VoidCallback? onSelected;

  @override
  Widget build(BuildContext context, WidgetRef ref) => ActionChip(
    label: Text('#$tag'),
    labelStyle: TextStyle(
      fontSize: TypographyTokens.micro,
      color: AppTheme.textSecondary,
    ),
    backgroundColor: AppTheme.surface2,
    onPressed: onSelected ?? () => browseWikiTag(ref, tag),
  );
}

/// Reads the live canonical vocabulary, including loading and failure states.
class WikiTagPicker extends ConsumerStatefulWidget {
  const WikiTagPicker({super.key});

  @override
  ConsumerState<WikiTagPicker> createState() => _WikiTagPickerState();
}

class _WikiTagPickerState extends ConsumerState<WikiTagPicker> {
  String _query = '';

  @override
  Widget build(BuildContext context) {
    final vocabulary = ref.watch(wikiTagsProvider);
    final english = Localizations.localeOf(context).languageCode == 'en';
    return GlassDialog(
      maxWidth: 440,
      title: Text(context.l10n.tags),
      content: SizedBox(
        height: 380,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            TextField(
              autofocus: true,
              style: AppTheme.fieldTextStyle,
              decoration: AppTheme.fieldDecoration(
                prefixIcon: Icon(
                  Icons.search,
                  size: DesignTokens.icon,
                  color: AppTheme.textSecondary,
                ),
                hintText: context.l10n.search,
              ),
              onChanged: (value) =>
                  setState(() => _query = value.trim().toLowerCase()),
            ),
            const SizedBox(height: AppTheme.space2),
            Expanded(
              child: vocabulary.when(
                loading: () => const Center(child: CircularProgressIndicator()),
                error: (error, _) => Column(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    AppErrorMessage(action: context.l10n.load, error: error),
                    TextButton(
                      onPressed: () => ref.invalidate(wikiTagsProvider),
                      child: Text(context.l10n.retry),
                    ),
                  ],
                ),
                data: (tags) {
                  final matches = tags
                      .where(
                        (tag) =>
                            isUserWikiTag(tag) &&
                            tag.toLowerCase().contains(_query),
                      )
                      .toList();
                  return ListView(
                    children: [
                      ListTile(
                        title: Text(
                          context.l10n.libraryAllFilter(context.l10n.tags),
                        ),
                        onTap: () => Navigator.pop(context, ''),
                      ),
                      if (matches.isEmpty)
                        Padding(
                          padding: const EdgeInsets.all(16),
                          child: Text(context.l10n.libraryNoMatch),
                        ),
                      for (final category in [...wikiTagCategories, 'other'])
                        if (matches.any(
                          (tag) => wikiTagCategory(tag) == category,
                        )) ...[
                          Padding(
                            padding: const EdgeInsets.fromLTRB(16, 12, 16, 4),
                            child: Text(
                              wikiTagCategoryLabel(category, english),
                              style: const TextStyle(
                                fontWeight: FontWeight.bold,
                              ),
                            ),
                          ),
                          for (final tag in matches.where(
                            (tag) => wikiTagCategory(tag) == category,
                          ))
                            ListTile(
                              title: Text(tag),
                              selected:
                                  ref.watch(wikiLibraryTagProvider) == tag,
                              onTap: () => Navigator.pop(context, tag),
                            ),
                        ],
                    ],
                  );
                },
              ),
            ),
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context),
          child: Text(context.l10n.cancel),
        ),
      ],
    );
  }
}
