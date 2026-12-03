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

String wikiTagCategoryLabel(String category, bool english) =>
    switch (category) {
      'topic' => english ? 'Topic' : '主题',
      'goal' => english ? 'Goal' : '目标',
      'method' => english ? 'Method' : '方法',
      'format' => english ? 'Format' : '形式',
      'status' => english ? 'Applicability' : '适用性',
      _ => english ? 'Uncategorized' : '未分类',
    };
