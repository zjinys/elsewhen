import '../l10n/localization.dart';

/// User-facing knowledge tags; operational markers stay in storage.
bool isUserWikiTag(String tag) =>
    !tag.startsWith('sys:') &&
    !tag.startsWith('lens-') &&
    !tag.startsWith('work-item-id:') &&
    !const {
      'import',
      'tweet',
      'note',
      'topic',
      'person',
      'project',
      'profile',
      'network',
      'memory',
      '编译知识',
      '跨资料主题',
      'human-planning-context',
      'work-item',
      'local-project',
      'project-source',
      'scout-research',
    }.contains(tag);

const wikiTagCategories = ['topic', 'goal', 'method', 'format', 'status'];
String wikiTagCategory(String tag) {
  final prefix = tag.split(':').first;
  return tag.contains(':') && wikiTagCategories.contains(prefix)
      ? prefix
      : 'other';
}

String wikiTagCategoryLabel(String category, AppLocalizations strings) =>
    switch (category) {
      'topic' => strings.pageKindTopic,
      'goal' => strings.syncKindGoal,
      'method' => strings.pageKindMethod,
      'format' => strings.wikiTagFormat,
      'status' => strings.wikiTagApplicability,
      _ => strings.wikiTagUncategorized,
    };
