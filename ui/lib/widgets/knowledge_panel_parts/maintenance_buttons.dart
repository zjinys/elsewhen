part of '../knowledge_panel.dart';

//! 知识维护对话框与引用入口按钮。

class KnowledgeMaintenanceButton extends StatelessWidget {
  const KnowledgeMaintenanceButton({super.key});
  @override
  Widget build(BuildContext context) => TextButton.icon(
    icon: const Icon(Icons.fact_check_outlined, size: 18),
    label: Text(context.l10n.knowledgeReview),
    onPressed: () => showKnowledgeMaintenance(context),
  );
}

class _MaintenanceDialog extends ConsumerStatefulWidget {
  const _MaintenanceDialog();

  @override
  ConsumerState<_MaintenanceDialog> createState() => _MaintenanceDialogState();
}

class _MaintenanceDialogState extends ConsumerState<_MaintenanceDialog> {
  int _tab = 0;

  @override
  Widget build(BuildContext context) {
    final proposals = ref.watch(knowledgeProposalsProvider);
    final issues = ref.watch(knowledgeIssuesProvider);
    final runs = ref.watch(knowledgeRunsProvider);

    final pendingList =
        proposals.value?.where((p) => p.status == 'pending').toList() ??
        const <api.KnowledgeProposal>[];
    final issueList = issues.value ?? const <api.KnowledgeIssue>[];
    final runList = runs.value ?? const <api.KnowledgeBackgroundRunDto>[];

    return Dialog(
      backgroundColor: AppTheme.surface0,
      insetPadding: const EdgeInsets.symmetric(horizontal: 24, vertical: 24),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(AppTheme.radiusLarge),
        side: BorderSide(color: AppTheme.boundaryColor),
      ),
      clipBehavior: Clip.antiAlias,
      child: ConstrainedBox(
        constraints: BoxConstraints(
          maxWidth: 920,
          maxHeight: MediaQuery.sizeOf(context).height * .86,
        ),
        child: Column(
          children: [
            _MaintenanceHeader(onClose: () => Navigator.pop(context)),
            _MaintenanceSectionBar(
              selectedIndex: _tab,
              onSelect: (index) => setState(() => _tab = index),
              pendingCount: pendingList.length,
              issueCount: issueList.length,
              runCount: runList.length,
            ),
            Expanded(
              child: switch (_tab) {
                0 => _ProposalsTab(proposals: proposals),
                1 => _ChecksTab(issues: issues),
                _ => _QueueAndRunsTab(runs: runs),
              },
            ),
          ],
        ),
      ),
    );
  }
}

class _MaintenanceHeader extends StatelessWidget {
  final VoidCallback onClose;

  const _MaintenanceHeader({required this.onClose});

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.fromLTRB(20, 14, 12, 12),
      color: AppTheme.surface1,
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.center,
        children: [
          Container(
            width: 34,
            height: 34,
            decoration: BoxDecoration(
              color: AppTheme.accentPrimary.withValues(alpha: 0.14),
              borderRadius: BorderRadius.circular(9),
            ),
            child: Icon(
              Icons.fact_check_outlined,
              size: 18,
              color: AppTheme.accentInk,
            ),
          ),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  context.l10n.knowledgeReview,
                  style: TextStyle(
                    fontSize: TypographyTokens.title,
                    fontWeight: FontWeight.w600,
                    color: AppTheme.textPrimary,
                  ),
                ),
                const SizedBox(height: 2),
                Text(
                  context
                      .l10n
                      .l6ReferenceKnowledgeIsOrganizedAutomaticallyYoucefad,
                  style: TextStyle(
                    fontSize: TypographyTokens.secondary,
                    color: AppTheme.textSecondary,
                  ),
                ),
              ],
            ),
          ),
          IconButton(
            tooltip: context.l10n.close,
            onPressed: onClose,
            icon: Icon(Icons.close, size: 18, color: AppTheme.textSecondary),
          ),
        ],
      ),
    );
  }
}

class _MaintenanceSectionBar extends StatelessWidget {
  final int selectedIndex;
  final ValueChanged<int> onSelect;
  final int pendingCount;
  final int issueCount;
  final int runCount;

  const _MaintenanceSectionBar({
    required this.selectedIndex,
    required this.onSelect,
    required this.pendingCount,
    required this.issueCount,
    required this.runCount,
  });

  @override
  Widget build(BuildContext context) {
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.fromLTRB(20, 0, 20, 12),
      decoration: BoxDecoration(
        color: AppTheme.surface1,
        border: Border(bottom: BorderSide(color: AppTheme.surface3)),
      ),
      child: Wrap(
        spacing: 8,
        runSpacing: 6,
        children: [
          _SectionTabPill(
            label: context.l10n.l6AwaitingReview28cc1,
            count: pendingCount,
            highlightBadge: pendingCount > 0,
            selected: selectedIndex == 0,
            onTap: () => onSelect(0),
          ),
          _SectionTabPill(
            label: context.l10n.l6SourceAndContentChecks5517e,
            count: issueCount,
            highlightBadge: false,
            selected: selectedIndex == 1,
            onTap: () => onSelect(1),
          ),
          _SectionTabPill(
            label: context.l10n.l6ProcessingQueueb0388,
            count: runCount,
            highlightBadge: false,
            selected: selectedIndex == 2,
            onTap: () => onSelect(2),
          ),
        ],
      ),
    );
  }
}

class _SectionTabPill extends StatelessWidget {
  final String label;
  final int count;
  final bool highlightBadge;
  final bool selected;
  final VoidCallback onTap;

  const _SectionTabPill({
    required this.label,
    required this.count,
    required this.highlightBadge,
    required this.selected,
    required this.onTap,
  });

  @override
  Widget build(BuildContext context) {
    return Material(
      color: selected ? AppTheme.surface3 : AppTheme.surface2,
      borderRadius: BorderRadius.circular(8),
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(8),
        hoverColor: AppTheme.surface3,
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 7),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(8),
            border: Border.all(
              color: selected ? AppTheme.boundaryColor : AppTheme.surface3,
            ),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                label,
                style: TextStyle(
                  fontSize: TypographyTokens.secondary,
                  fontWeight: selected ? FontWeight.w600 : FontWeight.w500,
                  color: selected
                      ? AppTheme.textPrimary
                      : AppTheme.textSecondary,
                ),
              ),
              if (count > 0) ...[
                const SizedBox(width: 6),
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 6,
                    vertical: 1,
                  ),
                  decoration: BoxDecoration(
                    color: highlightBadge
                        ? AppTheme.accentPrimary
                        : AppTheme.surface4,
                    borderRadius: BorderRadius.circular(10),
                  ),
                  child: Text(
                    '$count',
                    style: TextStyle(
                      fontSize: TypographyTokens.micro,
                      fontWeight: FontWeight.w700,
                      color: highlightBadge
                          ? AppTheme.surface0
                          : AppTheme.textSecondary,
                      fontFeatures: const [FontFeature.tabularFigures()],
                    ),
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

class _ProposalsTab extends StatelessWidget {
  final AsyncValue<List<api.KnowledgeProposal>> proposals;

  const _ProposalsTab({required this.proposals});

  @override
  Widget build(BuildContext context) {
    return proposals.when(
      loading: () => const Center(child: CircularProgressIndicator()),
      error: (e, _) => Padding(
        padding: const EdgeInsets.all(20),
        child: AppErrorMessage(
          action: context.l10n.load,
          error: _error(
            context,
            e,
            context: context.l10n.l6LoadProposal021f2,
          ),
        ),
      ),
      data: (items) {
        final pending = items.where((p) => p.status == 'pending').toList();
        if (pending.isEmpty) {
          return _MaintenanceEmptyState(
            icon: Icons.check_circle_outline,
            message: context.l10n.l6NoChangesNeedYourConfirmationNew743fb,
          );
        }
        final hasBatch = pending.any(
          (p) => p.pageId != null && p.baseHash != null,
        );
        final headerOffset = hasBatch ? 1 : 0;
        return ListView.builder(
          padding: const EdgeInsets.all(16),
          itemCount: pending.length + headerOffset,
          itemBuilder: (context, index) {
            if (hasBatch && index == 0) {
              return Padding(
                padding: const EdgeInsets.only(bottom: 12),
                child: KnowledgeBatchReview(
                  proposals: items,
                  preview: (p) => KnowledgeProposalCard(proposal: p),
                ),
              );
            }
            return KnowledgeProposalCard(
              proposal: pending[index - headerOffset],
            );
          },
        );
      },
    );
  }
}

class _ChecksTab extends StatelessWidget {
  final AsyncValue<List<api.KnowledgeIssue>> issues;

  const _ChecksTab({required this.issues});

  @override
  Widget build(BuildContext context) {
    return issues.when(
      loading: () => const Center(child: CircularProgressIndicator()),
      error: (e, _) => Padding(
        padding: const EdgeInsets.all(20),
        child: AppErrorMessage(
          action: context.l10n.load,
          error: _error(
            context,
            e,
            context: context.l10n.l6LoadCheckse2e22,
          ),
        ),
      ),
      data: (items) {
        if (items.isEmpty) {
          return _MaintenanceEmptyState(
            icon: Icons.verified_outlined,
            message: context.l10n.l6NoChecksNeedReview4053b,
          );
        }
        return ListView.builder(
          padding: const EdgeInsets.all(16),
          itemCount: items.length,
          itemBuilder: (context, index) => _IssueTile(issue: items[index]),
        );
      },
    );
  }
}

class _QueueAndRunsTab extends ConsumerWidget {
  final AsyncValue<List<api.KnowledgeBackgroundRunDto>> runs;

  const _QueueAndRunsTab({required this.runs});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final runItems = runs.value ?? const <api.KnowledgeBackgroundRunDto>[];
    return ListView(
      padding: const EdgeInsets.all(16),
      children: [
        Material(
          color: AppTheme.surface1,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(10),
            side: BorderSide(color: AppTheme.surface3),
          ),
          clipBehavior: Clip.antiAlias,
          child: Theme(
            data: Theme.of(context).copyWith(dividerColor: Colors.transparent),
            child: KnowledgeWorkQueueSection(
              onOpenPage: (slug) => _openPage(context, ref, slug),
            ),
          ),
        ),
        const SizedBox(height: 8),
        _outputsSectionTitle(
          context,
          context.l10n.l6RecentProcessingAndInsights23cc8,
          count: runItems.isEmpty ? null : runItems.length,
        ),
        runs.when(
          loading: () => const Padding(
            padding: EdgeInsets.symmetric(vertical: 12),
            child: LinearProgressIndicator(),
          ),
          error: (e, _) => AppErrorMessage(
            action: context.l10n.load,
            error: _error(
              context,
              e,
              context: context.l10n.l6LoadInsights25b9e,
            ),
          ),
          data: (items) {
            if (items.isEmpty) {
              return Padding(
                padding: const EdgeInsets.only(top: 8),
                child: _MaintenanceEmptyState(
                  icon: Icons.schedule_outlined,
                  message:
                      context.l10n.l6CheckedAutomaticallyInTheBackgroundAs34c09,
                ),
              );
            }
            return Column(
              children: [
                for (final run in items) _RunRecordCard(run: run),
              ],
            );
          },
        ),
      ],
    );
  }
}

class _RunRecordCard extends ConsumerWidget {
  final api.KnowledgeBackgroundRunDto run;

  const _RunRecordCard({required this.run});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final statusColor = switch (run.status) {
      'succeeded' => AppTheme.success,
      'running' => AppTheme.accentPrimary,
      _ => AppTheme.error,
    };
    final headline = run.status == 'succeeded'
        ? context.l10n.l6Arg0CompletedArg1Items30653(
            (switch (run.task) {
              'source-compilation' => context.l10n.l6SourceProcessingfbebb,
              'source-reading' => context.l10n.l6FullDocumentReadingc1da8,
              'knowledge-refresh' => context.l10n.l6SourceUpdateCheckc6668,
              'wiki-integration' =>
                context.l10n.l6TopicProcessingAndChecks872c6,
              _ => context.l10n.pageKindInsight,
            }).toString(),
            (run.resultCount).toString(),
          )
        : run.status == 'running'
        ? context.l10n.processing
        : context.l10n.l6FailedAutomaticRetryScheduledc9e00;

    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Material(
        color: AppTheme.surface1,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(10),
          side: BorderSide(color: AppTheme.surface3),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: run.sourceSlug == null
              ? null
              : () => _openPage(context, ref, run.sourceSlug!),
          hoverColor: AppTheme.surface2,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 11),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Container(
                      width: 8,
                      height: 8,
                      decoration: BoxDecoration(
                        color: statusColor,
                        shape: BoxShape.circle,
                      ),
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        headline,
                        style: TextStyle(
                          fontSize: TypographyTokens.body,
                          fontWeight: FontWeight.w600,
                          color: AppTheme.textPrimary,
                        ),
                      ),
                    ),
                    if (run.sourceSlug != null)
                      Icon(
                        Icons.chevron_right,
                        size: 16,
                        color: AppTheme.textTertiary,
                      ),
                  ],
                ),
                const SizedBox(height: 5),
                Wrap(
                  spacing: 8,
                  runSpacing: 4,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    if (run.sourceTitle != null)
                      Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 7,
                          vertical: 2,
                        ),
                        decoration: BoxDecoration(
                          color: AppTheme.surface2,
                          borderRadius: BorderRadius.circular(5),
                        ),
                        child: Text(
                          '${run.sourceTitle}${run.sourceVersion == null ? '' : ' · v${run.sourceVersion}'}',
                          style: TextStyle(
                            fontSize: TypographyTokens.micro,
                            color: AppTheme.textSecondary,
                          ),
                        ),
                      ),
                    Text(
                      run.startedAt,
                      style: TextStyle(
                        fontSize: TypographyTokens.micro,
                        color: AppTheme.textTertiary,
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                    ),
                    if (run.retryAt != null)
                      Text(
                        context.l10n.l6AutomaticRetryArg06d99e(run.retryAt!),
                        style: TextStyle(
                          fontSize: TypographyTokens.micro,
                          color: AppTheme.warning,
                        ),
                      ),
                  ],
                ),
                if (run.detail != null) ...[
                  const SizedBox(height: 6),
                  ProcessingNotes(note: run.detail!),
                ],
                if (run.error != null) ...[
                  const SizedBox(height: 6),
                  AppErrorMessage(
                    error: run.error!,
                    action: context.l10n.knowledgeProcessing,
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

class _MaintenanceEmptyState extends StatelessWidget {
  final IconData icon;
  final String message;

  const _MaintenanceEmptyState({required this.icon, required this.message});

  @override
  Widget build(BuildContext context) {
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(24),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 18),
          decoration: BoxDecoration(
            color: AppTheme.surface1,
            borderRadius: BorderRadius.circular(12),
            border: Border.all(color: AppTheme.surface3),
          ),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(icon, size: 28, color: AppTheme.textTertiary),
              const SizedBox(height: 10),
              Text(
                message,
                textAlign: TextAlign.center,
                style: TextStyle(
                  fontSize: TypographyTokens.secondary,
                  color: AppTheme.textSecondary,
                  height: 1.45,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class KnowledgeCitationsButton extends ConsumerWidget {
  final String messageId;
  const KnowledgeCitationsButton({super.key, required this.messageId});
  @override
  Widget build(BuildContext context, WidgetRef ref) => TextButton.icon(
    icon: const Icon(Icons.source_outlined, size: 14),
    label: Text(context.l10n.l6SupportingEvidenceabba3),
    onPressed: () async {
      try {
        final citations = await ref
            .read(knowledgeRepositoryProvider)
            .citations(messageId);
        if (!context.mounted) return;
        await showDialog<void>(
          context: context,
          builder: (context) => AlertDialog(
            title: Text(context.l10n.l6KnowledgeCitedInThisAnswer4ad6e),
            content: SizedBox(
              width: 680,
              child: SingleChildScrollView(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    if (citations.isEmpty)
                      Text(context.l10n.l6ThisAnswerHasNoSystemVerified0ba58),
                    for (final citation in citations) ...[
                      TextButton(
                        onPressed: () =>
                            _openPage(context, ref, citation.pageSlug),
                        child: Text(citation.title),
                      ),
                      Text('${citation.category} · ${citation.reason}'),
                      if (citation.applicableWhen.isNotEmpty)
                        Text(
                          context.l10n.l6ConditionsArg006edc(
                            (citation.applicableWhen).toString(),
                          ),
                        ),
                      SelectionArea(child: Text(citation.excerpt)),
                      for (final source in citation.sources)
                        TextButton(
                          child: Text('${source.title} · v${source.version}'),
                          onPressed: () async {
                            try {
                              final snapshot = await ref
                                  .read(knowledgeRepositoryProvider)
                                  .snapshot(source.snapshotId);
                              if (context.mounted) {
                                await showKnowledgeText(
                                  context,
                                  source.title,
                                  snapshot?.contentMd ??
                                      context
                                          .l10n
                                          .l6SourceVersionDoesNotExist8a671,
                                );
                              }
                            } catch (error) {
                              if (context.mounted) {
                                await showKnowledgeText(
                                  context,
                                  context.l10n.l6CouldNotLoadd9f60,
                                  _error(context, error),
                                );
                              }
                            }
                          },
                        ),
                      for (final id in citation.eventIds)
                        TextButton(
                          onPressed: () => _showEvent(context, ref, id),
                          child: Text(context.l10n.l6ViewSourceEvent3c3f9),
                        ),
                      const Divider(),
                    ],
                  ],
                ),
              ),
            ),
          ),
        );
      } catch (error) {
        if (context.mounted) {
          await showKnowledgeText(
            context,
            context.l10n.l6CouldNotLoadd9f60,
            _error(
              context,
              error,
              context: context.l10n.l6LoadSourceEventsaaf09,
            ),
          );
        }
      }
    },
  );
}
