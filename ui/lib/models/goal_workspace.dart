import '../bridge/api.dart' as api;

/// 目标执行清单单项。
class GoalChecklistItem {
  final String id;
  final String text;
  final bool done;
  final DateTime createdAt;

  const GoalChecklistItem({
    required this.id,
    required this.text,
    required this.done,
    required this.createdAt,
  });

  factory GoalChecklistItem.fromDto(api.GoalChecklistItemDto dto) {
    return GoalChecklistItem(
      id: dto.id,
      text: dto.text,
      done: dto.done,
      createdAt: DateTime.tryParse(dto.createdAt)?.toLocal() ?? DateTime.now(),
    );
  }
}

/// 目标工作区沉淀产出物 / 草稿。
class GoalDeliverable {
  final String id;
  final String title;
  final String content;
  final String? sourceMessageId;
  final DateTime updatedAt;

  const GoalDeliverable({
    required this.id,
    required this.title,
    required this.content,
    this.sourceMessageId,
    required this.updatedAt,
  });

  factory GoalDeliverable.fromDto(api.GoalDeliverableDto dto) {
    return GoalDeliverable(
      id: dto.id,
      title: dto.title,
      content: dto.content,
      sourceMessageId: dto.sourceMessageId,
      updatedAt: DateTime.tryParse(dto.updatedAt)?.toLocal() ?? DateTime.now(),
    );
  }
}

/// 单步目标的执行工作区快照。
class GoalWorkspace {
  final List<GoalChecklistItem> checklist;
  final List<GoalDeliverable> deliverables;

  const GoalWorkspace({
    this.checklist = const [],
    this.deliverables = const [],
  });

  factory GoalWorkspace.fromDto(api.GoalWorkspaceDto dto) {
    return GoalWorkspace(
      checklist: dto.checklist.map(GoalChecklistItem.fromDto).toList(),
      deliverables: dto.deliverables.map(GoalDeliverable.fromDto).toList(),
    );
  }

  int get doneCount => checklist.where((item) => item.done).length;
}

/// 目标关联的参考知识页摘要。
class GoalReference {
  final String id;
  final String slug;
  final String title;
  final String summary;

  const GoalReference({
    required this.id,
    required this.slug,
    required this.title,
    required this.summary,
  });

  factory GoalReference.fromDto(api.GoalReferenceDto dto) {
    return GoalReference(
      id: dto.id,
      slug: dto.slug,
      title: dto.title,
      summary: dto.summary,
    );
  }
}

class GoalReferencesData {
  final List<GoalReference> pages;
  final String? updatedAt;

  const GoalReferencesData({this.pages = const [], this.updatedAt});

  factory GoalReferencesData.fromDto(api.GoalReferencesDto dto) {
    return GoalReferencesData(
      pages: dto.pages.map(GoalReference.fromDto).toList(),
      updatedAt: dto.updatedAt,
    );
  }
}

class PlanningProfile {
  final String skills;
  final String resources;
  final String limits;
  final String preferences;
  final String? updatedAt;

  const PlanningProfile({
    this.skills = '',
    this.resources = '',
    this.limits = '',
    this.preferences = '',
    this.updatedAt,
  });

  factory PlanningProfile.fromDto(api.PlanningProfileDto dto) {
    return PlanningProfile(
      skills: dto.skills,
      resources: dto.resources,
      limits: dto.limits,
      preferences: dto.preferences,
      updatedAt: dto.updatedAt,
    );
  }

  bool get isEmpty =>
      skills.trim().isEmpty &&
      resources.trim().isEmpty &&
      limits.trim().isEmpty &&
      preferences.trim().isEmpty;

  api.PlanningProfileDto toDto() => api.PlanningProfileDto(
    skills: skills,
    resources: resources,
    limits: limits,
    preferences: preferences,
    updatedAt: updatedAt,
  );
}
