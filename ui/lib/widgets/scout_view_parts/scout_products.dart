part of '../scout_view.dart';

class ScoutProductWorkspace extends ConsumerStatefulWidget {
  const ScoutProductWorkspace({super.key});
  @override
  ConsumerState<ScoutProductWorkspace> createState() =>
      _ScoutProductWorkspaceState();
}

class _ScoutProductWorkspaceState extends ConsumerState<ScoutProductWorkspace> {
  late final _query = TextEditingController(
    text: ref.read(scoutProductQueryProvider),
  );
  @override
  void dispose() {
    _query.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final page = ref.watch(scoutProductPageProvider);
    final view = ref.watch(scoutProductViewProvider);
    final studies =
        ref.watch(scoutStudiesProvider).value ?? <Map<String, dynamic>>[];
    return Column(
      children: [
        Padding(
          padding: const EdgeInsets.all(16),
          child: Row(
            children: [
              Expanded(
                child: Text(
                  context.l10n.scoutDiscover,
                  style: TextStyle(
                    fontSize: 20,
                    fontWeight: FontWeight.w600,
                    color: AppTheme.textPrimary,
                  ),
                ),
              ),
              const _ScoutPreferencesButton(),
            ],
          ),
        ),
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
          child: TextField(
            controller: _query,
            decoration: InputDecoration(
              hintText: context.l10n.scoutSearchProducts,
              prefixIcon: const Icon(Icons.search),
              suffixIcon: IconButton(
                icon: const Icon(Icons.arrow_forward),
                onPressed: () => ref
                    .read(scoutProductQueryProvider.notifier)
                    .set(_query.text.trim()),
              ),
            ),
            onSubmitted: (s) =>
                ref.read(scoutProductQueryProvider.notifier).set(s.trim()),
          ),
        ),
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          child: Align(
            alignment: Alignment.centerLeft,
            child: LayoutBuilder(
              builder: (context, constraints) {
                final options = [
                  for (final option in ['signals', 'growth', 'price', 'all'])
                    ChoiceChip(
                      label: Text(switch (option) {
                        'signals' => context.l10n.scoutWhyNow,
                        'growth' => context.l10n.scoutGrowthSignals,
                        'price' => context.l10n.scoutPriceSignals,
                        _ => context.l10n.scoutAllProducts,
                      }),
                      selected: view == option,
                      onSelected: (_) => ref
                          .read(scoutProductViewProvider.notifier)
                          .set(option),
                    ),
                ];
                // 来源筛选不在这里：来源数量无上限，平铺 chip 放不下，
                // 已收进左侧导航的情报来源面板（sidebar_scout_tab.dart）。
                return constraints.maxWidth < 640
                    ? SingleChildScrollView(
                        scrollDirection: Axis.horizontal,
                        child: Row(
                          children: [
                            for (final option in options) ...[
                              option,
                              const SizedBox(width: 8),
                            ],
                          ],
                        ),
                      )
                    : Wrap(spacing: 8, runSpacing: 6, children: options);
              },
            ),
          ),
        ),
        Expanded(
          child: page.when(
            loading: () => const Center(child: CircularProgressIndicator()),
            error: (e, _) => Center(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(
                    '$e'.contains('scout_upgrade_required')
                        ? context.l10n.scoutUpgradeRequired
                        : context.errorMessage(
                            context.l10n.scoutDiscover,
                            e,
                            log: false,
                          ),
                  ),
                  TextButton(
                    onPressed: () => ref.invalidate(scoutProductPageProvider),
                    child: Text(context.l10n.scoutRetry),
                  ),
                  TextButton(
                    onPressed: () => ref
                        .read(scoutWorkspaceProvider.notifier)
                        .set(ScoutWorkspace.activity),
                    child: Text(context.l10n.scoutActivityLog),
                  ),
                ],
              ),
            ),
            data: (p) {
              final visible = p.items.where((product) {
                final study = studies
                    .where(
                      (s) =>
                          s['instance_id'] == p.instance &&
                          (s['product_id'] == product.id ||
                              (product.data['aliases'] as List? ?? []).contains(
                                s['product_id'],
                              )),
                    )
                    .firstOrNull;
                return view == 'all' ||
                    (product.reasons.isNotEmpty &&
                        (study == null ||
                            study['state'] != 'rejected' ||
                            scoutHasNewEvidence(product, study)));
              }).toList();
              return Column(
                children: [
                  if (view != 'all' && p.indexPending > 0)
                    Padding(
                      padding: const EdgeInsets.all(8),
                      child: Text(context.l10n.scoutPreparingSignals),
                    ),
                  if (p.stale)
                    Padding(
                      padding: const EdgeInsets.all(8),
                      child: Text(context.l10n.scoutStale),
                    ),
                  Expanded(
                    child: visible.isEmpty && p.next == null
                        ? Center(child: Text(context.l10n.scoutNoProducts))
                        : LayoutBuilder(
                            builder: (context, c) {
                              final columns = ((c.maxWidth - 32) / 320)
                                  .floor()
                                  .clamp(1, 4);
                              final rows = (visible.length / columns).ceil();
                              final sources =
                                  ref
                                      .watch(scoutProductSourcesProvider)
                                      .toList()
                                    ..sort();
                              return ListView.separated(
                                key: PageStorageKey(
                                  'scout-products-${ref.watch(scoutProductQueryProvider)}:${jsonEncode(sources)}:$view',
                                ),
                                padding: const EdgeInsets.all(16),
                                separatorBuilder: (_, _) =>
                                    const SizedBox(height: 14),
                                itemCount: rows + (p.next == null ? 0 : 1),
                                itemBuilder: (context, i) => i == rows
                                    ? Center(
                                        child: TextButton(
                                          onPressed: () async {
                                            try {
                                              await ref
                                                  .read(
                                                    scoutProductPageProvider
                                                        .notifier,
                                                  )
                                                  .more();
                                            } catch (e) {
                                              if (context.mounted) {
                                                FeedbackToast.of(context).show(
                                                  SnackBar(
                                                    content: Text(
                                                      context.errorMessage(
                                                        context
                                                            .l10n
                                                            .scoutLoadMore,
                                                        e,
                                                      ),
                                                    ),
                                                  ),
                                                );
                                              }
                                            }
                                          },
                                          child: Text(
                                            context.l10n.scoutLoadMore,
                                          ),
                                        ),
                                      )
                                    : Row(
                                        crossAxisAlignment:
                                            CrossAxisAlignment.start,
                                        children: [
                                          for (
                                            var column = 0;
                                            column < columns;
                                            column++
                                          ) ...[
                                            if (column > 0)
                                              const SizedBox(width: 14),
                                            Expanded(
                                              child:
                                                  i * columns + column <
                                                      visible.length
                                                  ? _ProductCard(
                                                      product:
                                                          visible[i * columns +
                                                              column],
                                                      instance: p.instance,
                                                    )
                                                  : const SizedBox.shrink(),
                                            ),
                                          ],
                                        ],
                                      ),
                              );
                            },
                          ),
                  ),
                ],
              );
            },
          ),
        ),
      ],
    );
  }
}

class _ProductCard extends ConsumerWidget {
  final ScoutProduct product;
  final String instance;
  const _ProductCard({required this.product, required this.instance});
  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final facts = _productFacts(context, product);
    final source = scoutSourceIdentity(
      context,
      product.source,
      scoutSourceDisplayName(ref, product.source),
    );
    final hasDescription = product.description != null;
    final identity = [
      product.category,
      product.maker,
    ].whereType<String>().join(' · ');
    final isFirstObservation =
        product.reasons.isNotEmpty &&
        product.reasons.first['kind'] == 'new_scope';
    final firstObservedAt = isFirstObservation
        ? '${product.reasons.first['to_at'] ?? ''}'
        : '';
    return Card(
      margin: EdgeInsets.zero,
      clipBehavior: Clip.antiAlias,
      color: AppTheme.surface1,
      child: InkWell(
        onTap: () => _showProduct(context, product, instance),
        child: Padding(
          padding: const EdgeInsets.all(16),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Tooltip(
                    message: '${source.platform} · ${source.topic}',
                    child: ScoutSourceIcon(source: source),
                  ),
                  const SizedBox(width: 10),
                  Expanded(
                    child: Text(
                      product.title,
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        fontSize: 16,
                        fontWeight: FontWeight.w600,
                        color: AppTheme.textPrimary,
                      ),
                    ),
                  ),
                  if ((ref.watch(scoutStudiesProvider).value ??
                          <Map<String, dynamic>>[])
                      .any(
                        (s) =>
                            s['instance_id'] == instance &&
                            (s['product_id'] == product.id ||
                                (product.data['aliases'] as List? ?? [])
                                    .contains(s['product_id'])),
                      ))
                    Tooltip(
                      message: context.l10n.scoutStudies,
                      child: Icon(
                        Icons.bookmark_outline,
                        size: DesignTokens.iconMicro,
                        color: AppTheme.accentPrimary,
                      ),
                    ),
                ],
              ),
              if (product.data['affiliate'] case final Map affiliate)
                if (affiliate['status'] == 'confirmed' &&
                    affiliate['reward_type'] == 'cash' &&
                    affiliate['stale'] == false)
                  Padding(
                    padding: const EdgeInsets.only(top: 10),
                    child: Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 8,
                        vertical: 4,
                      ),
                      decoration: BoxDecoration(
                        color: AppTheme.success.withValues(alpha: 0.12),
                        borderRadius: BorderRadius.circular(6),
                        border: Border.all(
                          color: AppTheme.success.withValues(alpha: 0.28),
                          width: 0.5,
                        ),
                      ),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Icon(
                            Icons.verified_outlined,
                            size: DesignTokens.iconMicro,
                            color: AppTheme.success,
                          ),
                          const SizedBox(width: 5),
                          Flexible(
                            child: Text(
                              context.l10n.scoutAffiliateConfirmed,
                              overflow: TextOverflow.ellipsis,
                              style: TextStyle(
                                color: AppTheme.success,
                                fontSize: 12,
                                fontWeight: FontWeight.w600,
                              ),
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
              if (identity.isNotEmpty)
                Padding(
                  padding: const EdgeInsets.only(top: 4),
                  child: Text(
                    identity,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 12,
                      color: AppTheme.textSecondary,
                    ),
                  ),
                ),
              const SizedBox(height: 8),
              Text(
                product.description ?? context.l10n.scoutPurposeMissing,
                maxLines: 3,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(
                  fontSize: 14,
                  height: 1.5,
                  color: hasDescription
                      ? AppTheme.textPrimary
                      : AppTheme.textSecondary,
                ),
              ),
              if (!hasDescription && product.link != null)
                TextButton.icon(
                  onPressed: () => launchUrl(
                    Uri.parse(product.link!),
                    mode: LaunchMode.externalApplication,
                  ),
                  icon: const Icon(Icons.open_in_new, size: 13),
                  label: Text(context.l10n.scoutReadIntroduction),
                  style: TextButton.styleFrom(
                    visualDensity: VisualDensity.compact,
                    padding: EdgeInsets.zero,
                  ),
                ),
              if (facts.isNotEmpty) ...[
                const SizedBox(height: 12),
                Wrap(
                  spacing: 12,
                  runSpacing: 6,
                  children: [
                    for (final fact in facts)
                      Tooltip(
                        message: fact.label,
                        child: Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Icon(
                              fact.icon,
                              size: DesignTokens.iconMicro,
                              color: AppTheme.textSecondary,
                            ),
                            const SizedBox(width: 4),
                            Text(
                              fact.value,
                              style: TextStyle(
                                fontSize: 12,
                                color: AppTheme.textSecondary,
                              ),
                            ),
                          ],
                        ),
                      ),
                  ],
                ),
              ],
              const SizedBox(height: 12),
              Container(
                width: double.infinity,
                padding: const EdgeInsets.symmetric(
                  horizontal: 10,
                  vertical: 8,
                ),
                decoration: BoxDecoration(
                  color: AppTheme.surface2,
                  borderRadius: BorderRadius.circular(8),
                ),
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Icon(
                      isFirstObservation
                          ? Icons.add_circle_outline
                          : Icons.insights_outlined,
                      size: DesignTokens.iconMicro,
                      color: AppTheme.textSecondary,
                    ),
                    const SizedBox(width: 6),
                    Expanded(
                      child: Tooltip(
                        message: isFirstObservation
                            ? context.l10n.scoutNewScope
                            : context.l10n.scoutWhyNow,
                        child: Text(
                          isFirstObservation
                              ? context.l10n.scoutFirstObservedOn(
                                  _day(firstObservedAt),
                                )
                              : _lead(context, product),
                          maxLines: 3,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                            fontSize: 12,
                            height: 1.45,
                            color: AppTheme.textSecondary,
                          ),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(height: 10),
              Row(
                children: [
                  FilledButton.tonal(
                    onPressed: () =>
                        _editResearch(context, ref, product, instance),
                    style: FilledButton.styleFrom(
                      visualDensity: VisualDensity.compact,
                      padding: const EdgeInsets.symmetric(horizontal: 12),
                    ),
                    child: Text(context.l10n.scoutStudy),
                  ),
                  TextButton(
                    onPressed: () => _editResearch(
                      context,
                      ref,
                      product,
                      instance,
                      initialState: 'watching',
                    ),
                    child: Text(context.l10n.scoutStateWatching),
                  ),
                  const Spacer(),
                  IconButton(
                    tooltip: context.l10n.scoutNotRelevant,
                    icon: const Icon(Icons.visibility_off_outlined, size: 17),
                    onPressed: () => _editResearch(
                      context,
                      ref,
                      product,
                      instance,
                      initialState: 'rejected',
                    ),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}

bool _hasDisplayableAffiliate(Object? value) {
  if (value is! Map) return false;
  if (value['status'] == 'confirmed' && value['reward_type'] == 'cash') {
    return true;
  }
  final quote = value['evidence_quote'];
  final link = Uri.tryParse('${value['program_url'] ?? ''}');
  final hasLink =
      link != null && link.scheme == 'https' && link.host.isNotEmpty;
  return (quote is String && quote.trim().isNotEmpty) || hasLink;
}

typedef _ProductFact = ({IconData icon, String label, String value});

class _AffiliateDetail extends StatelessWidget {
  const _AffiliateDetail({required this.value});
  final Object? value;
  @override
  Widget build(BuildContext context) {
    final dark = Theme.of(context).brightness == Brightness.dark;
    final data = value is Map ? value as Map : const {};
    final quote = data['evidence_quote'];
    final link = Uri.tryParse('${data['program_url'] ?? ''}');
    final checked = data['checked_at'];
    final isStale = data['stale'] == true;
    final isConfirmed =
        !isStale &&
        data['status'] == 'confirmed' &&
        data['reward_type'] == 'cash';
    final isUnavailable = !isStale && data['status'] == 'unavailable';
    final label = isStale
        ? context.l10n.scoutAffiliateStale
        : isConfirmed
        ? context.l10n.scoutAffiliateConfirmed
        : isUnavailable
        ? context.l10n.scoutAffiliateUnavailable
        : context.l10n.scoutAffiliateUnknown;
    final tone = isConfirmed
        ? AppTheme.success
        : isStale
        ? AppTheme.warning
        : AppTheme.textSecondary;
    final icon = isConfirmed
        ? Icons.verified_outlined
        : isStale
        ? Icons.history_toggle_off
        : isUnavailable
        ? Icons.block_outlined
        : Icons.help_outline;
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: AppTheme.surface1.withValues(alpha: dark ? 0.65 : 0.9),
        borderRadius: BorderRadius.circular(10),
        border: Border.all(
          color: isConfirmed || isStale
              ? tone.withValues(alpha: 0.28)
              : (dark
                    ? Colors.white.withValues(alpha: 0.08)
                    : const Color(0xFF1E2638).withValues(alpha: 0.08)),
          width: 0.5,
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(icon, size: DesignTokens.iconMicro, color: tone),
              const SizedBox(width: 6),
              Expanded(
                child: Text(
                  label,
                  style: TextStyle(
                    fontSize: TypographyTokens.secondary,
                    fontWeight: FontWeight.w600,
                    color: tone,
                  ),
                ),
              ),
            ],
          ),
          if (quote is String && quote.isNotEmpty)
            Container(
              margin: const EdgeInsets.only(top: 10),
              padding: const EdgeInsets.only(left: 10),
              decoration: BoxDecoration(
                border: Border(
                  left: BorderSide(
                    color: tone.withValues(alpha: 0.5),
                    width: 2,
                  ),
                ),
              ),
              child: SelectableText(
                quote,
                style: TextStyle(
                  fontSize: 13,
                  height: 1.5,
                  color: AppTheme.textPrimary,
                ),
              ),
            ),
          if (checked is String)
            Padding(
              padding: const EdgeInsets.only(top: 6),
              child: Text(
                context.l10n.scoutAffiliateChecked(_exactTime(checked)),
                style: TextStyle(
                  fontSize: TypographyTokens.micro,
                  color: AppTheme.textTertiary,
                ),
              ),
            ),
          if (link != null && link.scheme == 'https' && link.host.isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(top: 6),
              child: TextButton.icon(
                onPressed: () =>
                    launchUrl(link, mode: LaunchMode.externalApplication),
                icon: const Icon(Icons.open_in_new, size: 14),
                label: Text(context.l10n.scoutAffiliateProgram),
                style: TextButton.styleFrom(
                  visualDensity: VisualDensity.compact,
                  padding: const EdgeInsets.symmetric(
                    horizontal: 8,
                    vertical: 4,
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

List<_ProductFact> _productFacts(BuildContext context, ScoutProduct product) {
  final payload = product.payload;
  final result = <_ProductFact>[];
  final rank = payload['rank'];
  if (rank is num && rank.isFinite && rank > 0) {
    result.add((
      icon: Icons.leaderboard_outlined,
      label: context.l10n.scoutMetricRank,
      value: '#${rank.toInt()}',
    ));
  }
  final rating = payload['rating'] ?? payload['ratings_average'];
  final count = payload['rating_count'] ?? payload['ratings_count'];
  if (rating is num && rating.isFinite && rating >= 0 && rating <= 5) {
    final reviews = count is num && count.isFinite && count >= 0
        ? ' · ${NumberFormat.compact(locale: context.l10n.localeName).format(count)} ${context.l10n.scoutMetricReviews}'
        : '';
    result.add((
      icon: Icons.star_outline,
      label:
          '${context.l10n.scoutMetricRating} · ${context.l10n.scoutMetricReviews}',
      value: '${rating.toStringAsFixed(1)}/5$reviews',
    ));
  }
  final stars = payload['stargazers_count'];
  if (stars is num && stars.isFinite && stars >= 0) {
    result.add((
      icon: Icons.star_outline,
      label: context.l10n.scoutMetricStars,
      value: NumberFormat.compact(locale: context.l10n.localeName)
          .format(stars),
    ));
  }
  final price = payload['price_cents'];
  final currency = payload['currency_code'];
  if (price is num &&
      price.isFinite &&
      price >= 0 &&
      currency is String &&
      currency.isNotEmpty) {
    result.add((
      icon: Icons.sell_outlined,
      label: context.l10n.scoutKnownPrice,
      value: price == 0
          ? product.source.startsWith('appstore')
                ? context.l10n.scoutFreeDownload
                : context.l10n.scoutListedFree
          : '$currency ${(price / 100).toStringAsFixed(2)}',
    ));
  }
  return result.take(3).toList();
}

String _price(BuildContext context, ScoutProduct p) {
  final amount = p.payload['price_cents'];
  return amount is num
      ? '${context.l10n.scoutKnownPrice}: ${p.payload['currency_code'] ?? ''} ${(amount / 100).toStringAsFixed(2)}'
      : context.l10n.scoutPriceUnknown;
}

String _trendNumbers(BuildContext context, ScoutProduct p, Map r) {
  final metric = '${r['metric']}';
  final from = r['from'], to = r['to'];
  if (metric == 'rank' && from is num && to is num) {
    final delta = from - to;
    return '${_fieldLabel(context, metric)} $from → $to · ${delta >= 0 ? context.l10n.scoutRankUp(delta.abs().toInt()) : context.l10n.scoutRankDown(delta.abs().toInt())}';
  }
  if (metric == 'price_cents' && from is num && to is num) {
    return '${p.payload['currency_code'] ?? ''} ${(from / 100).toStringAsFixed(2)} → ${(to / 100).toStringAsFixed(2)}';
  }
  return '${_fieldLabel(context, metric)} $from → $to';
}

String _lead(BuildContext context, ScoutProduct p) {
  if (p.reasons.isEmpty) return context.l10n.scoutNoSignal;
  final r = p.reasons.first;
  if (r['kind'] == 'new_scope') {
    return '${context.l10n.scoutNewScope}\n${_day('${r['to_at']}')}';
  }
  return '${r['days'] == 0 ? context.l10n.scoutRecent : '${r['days']}d'} · ${_trendNumbers(context, p, r)}\n${_day('${r['from_at']}')} – ${_day('${r['to_at']}')}';
}

Future<void> _showProduct(
  BuildContext context,
  ScoutProduct product,
  String instance,
) => showGeneralDialog<void>(
  context: context,
  barrierDismissible: true,
  barrierLabel: MaterialLocalizations.of(context).modalBarrierDismissLabel,
  barrierColor: Colors.black.withValues(alpha: .42),
  transitionDuration: Duration(
    milliseconds: MediaQuery.disableAnimationsOf(context) ? 0 : 220,
  ),
  transitionBuilder: (context, a, b, child) => SlideTransition(
    position: Tween<Offset>(
      begin: const Offset(1, 0),
      end: Offset.zero,
    ).animate(CurvedAnimation(parent: a, curve: Curves.easeOutCubic)),
    child: child,
  ),
  pageBuilder: (ctx, _, secondary) {
    final dark = Theme.of(ctx).brightness == Brightness.dark;
    return Align(
      alignment: Alignment.centerRight,
      child: Container(
        width: MediaQuery.sizeOf(ctx).width.clamp(0, 680),
        height: double.infinity,
        decoration: BoxDecoration(
          color: AppTheme.surface1,
          border: Border(left: BorderSide(color: AppTheme.boundaryColor)),
          boxShadow: ShadowTokens.overlay(dark),
        ),
        child: Material(
          type: MaterialType.transparency,
          child: SafeArea(
            child: _ProductDetail(
              product: product,
              instance: instance,
              onClose: () => Navigator.pop(ctx),
            ),
          ),
        ),
      ),
    );
  },
);

class _ProductDetail extends ConsumerWidget {
  final ScoutProduct product;
  final String instance;
  final VoidCallback onClose;
  const _ProductDetail({
    required this.product,
    required this.instance,
    required this.onClose,
  });
  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final dark = Theme.of(context).brightness == Brightness.dark;
    final detail = ref.watch(scoutProductDetailProvider(product.id));
    final facts = _productFacts(context, product);
    final identity = [
      product.category,
      product.maker,
    ].whereType<String>().toList();
    final hasKnownPrice = product.payload['price_cents'] is num;
    final isNewScope =
        product.reasons.isNotEmpty &&
        product.reasons.first['kind'] == 'new_scope';
    final hasNewEvidence =
        (ref.watch(scoutStudiesProvider).value ?? <Map<String, dynamic>>[]).any(
          (s) =>
              s['instance_id'] == instance &&
              (s['product_id'] == product.id ||
                  (product.data['aliases'] as List? ?? []).contains(
                    s['product_id'],
                  )) &&
              scoutHasNewEvidence(product, s),
        );
    final affiliateValue =
        detail.value?['affiliate'] ?? product.data['affiliate'];
    final showAffiliate = _hasDisplayableAffiliate(affiliateValue);

    return ContentFontScope(
      child: Column(
        children: [
          Container(
            padding: const EdgeInsets.fromLTRB(24, 12, 12, 12),
            decoration: BoxDecoration(
              color: AppTheme.surface1,
              border: Border(bottom: DesignTokens.hairlineSide(dark)),
            ),
            child: Row(
              children: [
                Expanded(child: ScoutSourceBadge(sourceId: product.source)),
                IconButton(
                  tooltip: context.l10n.close,
                  onPressed: onClose,
                  icon: const Icon(Icons.close, size: 20),
                ),
              ],
            ),
          ),
          Expanded(
            child: ListView(
              padding: const EdgeInsets.fromLTRB(24, 20, 24, 32),
              children: [
                SelectableText(
                  product.title,
                  style: TextStyle(
                    fontSize: 24,
                    fontWeight: FontWeight.w700,
                    height: 1.25,
                    letterSpacing: -0.3,
                    color: AppTheme.textPrimary,
                  ),
                ),
                if (identity.isNotEmpty)
                  Padding(
                    padding: const EdgeInsets.only(top: 8),
                    child: Row(
                      children: [
                        Icon(
                          Icons.person_outline,
                          size: DesignTokens.iconMicro,
                          color: AppTheme.textTertiary,
                        ),
                        const SizedBox(width: 6),
                        Expanded(
                          child: Text(
                            identity.join(' · '),
                            style: TextStyle(
                              fontSize: TypographyTokens.secondary,
                              color: AppTheme.textSecondary,
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                const SizedBox(height: 14),
                if (product.description != null)
                  TranslatableText(
                    product.description!,
                    style: TextStyle(
                      fontSize: TypographyTokens.reading,
                      height: 1.6,
                      color: AppTheme.textPrimary.withValues(alpha: 0.92),
                    ),
                  )
                else
                  Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 12,
                      vertical: 10,
                    ),
                    decoration: BoxDecoration(
                      color: AppTheme.surface2,
                      borderRadius: BorderRadius.circular(10),
                      border: DesignTokens.hairlineBorder(dark),
                    ),
                    child: Row(
                      children: [
                        Icon(
                          Icons.info_outline,
                          size: DesignTokens.iconMicro,
                          color: AppTheme.textTertiary,
                        ),
                        const SizedBox(width: 8),
                        Expanded(
                          child: Text(
                            context.l10n.scoutPurposeMissing,
                            style: TextStyle(
                              fontSize: 13,
                              color: AppTheme.textSecondary,
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                if (facts.isNotEmpty) ...[
                  const SizedBox(height: 14),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      for (final fact in facts)
                        _DetailFactChip(fact: fact, dark: dark),
                    ],
                  ),
                ],
                if (hasNewEvidence) ...[
                  const SizedBox(height: 14),
                  Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 12,
                      vertical: 10,
                    ),
                    decoration: BoxDecoration(
                      color: AppTheme.warning.withValues(alpha: 0.10),
                      borderRadius: BorderRadius.circular(10),
                      border: Border.all(
                        color: AppTheme.warning.withValues(alpha: 0.30),
                        width: 0.5,
                      ),
                    ),
                    child: Row(
                      children: [
                        Icon(
                          Icons.update_outlined,
                          size: DesignTokens.iconMicro,
                          color: AppTheme.warning,
                        ),
                        const SizedBox(width: 8),
                        Expanded(
                          child: Text(
                            context.l10n.scoutResearchSourceChanged,
                            style: TextStyle(
                              fontSize: TypographyTokens.secondary,
                              color: AppTheme.warning,
                              fontWeight: FontWeight.w500,
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ],
                const SizedBox(height: 18),
                Wrap(
                  spacing: 10,
                  runSpacing: 10,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    FilledButton.icon(
                      onPressed: () =>
                          _editResearch(context, ref, product, instance),
                      icon: const Icon(Icons.science_outlined, size: 18),
                      label: Text(context.l10n.scoutStudy),
                      style: FilledButton.styleFrom(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 18,
                          vertical: 10,
                        ),
                      ),
                    ),
                    if (product.link != null)
                      OutlinedButton.icon(
                        onPressed: () => launchUrl(
                          Uri.parse(product.link!),
                          mode: LaunchMode.externalApplication,
                        ),
                        icon: const Icon(Icons.open_in_new, size: 16),
                        label: Text(context.l10n.scoutOpenSource),
                        style: OutlinedButton.styleFrom(
                          padding: const EdgeInsets.symmetric(
                            horizontal: 16,
                            vertical: 10,
                          ),
                        ),
                      ),
                  ],
                ),
                const SizedBox(height: 22),
                _DetailSectionCard(
                  dark: dark,
                  icon: Icons.insights_outlined,
                  iconColor: AppTheme.accentPrimary,
                  title: context.l10n.scoutWhyNow,
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Container(
                        width: double.infinity,
                        padding: const EdgeInsets.all(12),
                        decoration: BoxDecoration(
                          color: AppTheme.surface1.withValues(
                            alpha: dark ? 0.65 : 0.9,
                          ),
                          borderRadius: BorderRadius.circular(10),
                          border: DesignTokens.hairlineBorder(dark),
                        ),
                        child: Row(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Padding(
                              padding: const EdgeInsets.only(top: 2),
                              child: Icon(
                                isNewScope
                                    ? Icons.add_circle_outline
                                    : Icons.trending_up,
                                size: DesignTokens.iconMicro,
                                color: AppTheme.accentPrimary,
                              ),
                            ),
                            const SizedBox(width: 8),
                            Expanded(
                              child: Text(
                                _lead(context, product),
                                style: TextStyle(
                                  fontSize: 13,
                                  height: 1.5,
                                  color: AppTheme.textPrimary,
                                ),
                              ),
                            ),
                          ],
                        ),
                      ),
                      if (showAffiliate) ...[
                        const SizedBox(height: 10),
                        _AffiliateDetail(value: affiliateValue),
                      ],
                    ],
                  ),
                ),
                const SizedBox(height: 12),
                LayoutBuilder(
                  builder: (context, constraints) {
                    final priceCard = _DetailSectionCard(
                      dark: dark,
                      icon: Icons.sell_outlined,
                      iconColor: hasKnownPrice
                          ? AppTheme.accentPrimary
                          : AppTheme.textTertiary,
                      title: context.l10n.scoutKnownPrice,
                      titleStyle: TextStyle(
                        fontSize: 13,
                        fontWeight: FontWeight.w600,
                        color: AppTheme.textSecondary,
                      ),
                      child: Text(
                        _price(context, product),
                        style: TextStyle(
                          fontSize: 13,
                          height: 1.5,
                          fontWeight: hasKnownPrice
                              ? FontWeight.w600
                              : FontWeight.w400,
                          color: hasKnownPrice
                              ? AppTheme.textPrimary
                              : AppTheme.textSecondary,
                        ),
                      ),
                    );
                    final gapsCard = _DetailSectionCard(
                      dark: dark,
                      icon: Icons.rule_outlined,
                      iconColor: AppTheme.warning,
                      title: context.l10n.scoutEvidenceGaps,
                      titleStyle: TextStyle(
                        fontSize: 13,
                        fontWeight: FontWeight.w600,
                        color: AppTheme.textSecondary,
                      ),
                      child: Text(
                        context.l10n.scoutGapsHelp,
                        style: TextStyle(
                          fontSize: 13,
                          height: 1.5,
                          color: AppTheme.textSecondary,
                        ),
                      ),
                    );
                    if (constraints.maxWidth >= 460) {
                      return IntrinsicHeight(
                        child: Row(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            Expanded(child: priceCard),
                            const SizedBox(width: 12),
                            Expanded(child: gapsCard),
                          ],
                        ),
                      );
                    }
                    return Column(
                      children: [
                        priceCard,
                        const SizedBox(height: 12),
                        gapsCard,
                      ],
                    );
                  },
                ),
                if (product.trends.isNotEmpty) ...[
                  const SizedBox(height: 12),
                  _DetailSectionCard(
                    dark: dark,
                    icon: Icons.show_chart,
                    iconColor: AppTheme.accentPrimary,
                    title: context.l10n.scoutWindow,
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        for (final (i, t) in product.trends.indexed) ...[
                          if (i > 0) ...[
                            const SizedBox(height: 14),
                            Divider(
                              height: 1,
                              thickness: 0.5,
                              color: dark
                                  ? Colors.white.withValues(alpha: 0.06)
                                  : const Color(0xFF1E2638)
                                        .withValues(alpha: 0.06),
                            ),
                            const SizedBox(height: 14),
                          ],
                          Row(
                            children: [
                              Expanded(
                                child: Text(
                                  '${t['days']}d · ${_trendNumbers(context, product, t)}',
                                  style: TextStyle(
                                    fontSize: 13,
                                    fontWeight: FontWeight.w600,
                                    color: AppTheme.textPrimary,
                                  ),
                                ),
                              ),
                              if (t['complete'] != true)
                                Container(
                                  padding: const EdgeInsets.symmetric(
                                    horizontal: 7,
                                    vertical: 2,
                                  ),
                                  decoration: BoxDecoration(
                                    color: AppTheme.warning.withValues(
                                      alpha: 0.12,
                                    ),
                                    borderRadius: BorderRadius.circular(6),
                                  ),
                                  child: Text(
                                    context.l10n.scoutHistoryIncomplete,
                                    style: TextStyle(
                                      fontSize: TypographyTokens.micro,
                                      color: AppTheme.warning,
                                    ),
                                  ),
                                ),
                            ],
                          ),
                          const SizedBox(height: 4),
                          Text(
                            '${_exactTime('${t['from_at']}')} – ${_exactTime('${t['to_at']}')} · ${context.l10n.scoutCoverage} ${t['samples']}',
                            style: TextStyle(
                              fontSize: TypographyTokens.micro,
                              color: AppTheme.textTertiary,
                            ),
                          ),
                          if (t['series'] is List &&
                              (t['series'] as List).length > 1)
                            Container(
                              margin: const EdgeInsets.only(top: 10),
                              padding: const EdgeInsets.fromLTRB(10, 12, 10, 8),
                              decoration: BoxDecoration(
                                color: AppTheme.surface1.withValues(
                                  alpha: dark ? 0.65 : 0.9,
                                ),
                                borderRadius: BorderRadius.circular(8),
                                border: DesignTokens.hairlineBorder(dark),
                              ),
                              child: SizedBox(
                                height: 68,
                                width: double.infinity,
                                child: CustomPaint(
                                  painter: _ScoutTrendPainter(
                                    (t['series'] as List)
                                        .whereType<Map>()
                                        .where((p) => p['value'] is num)
                                        .map(
                                          (p) => (
                                            DateTime.parse('${p['at']}')
                                                .millisecondsSinceEpoch
                                                .toDouble(),
                                            (p['value'] as num).toDouble(),
                                          ),
                                        )
                                        .toList(),
                                    AppTheme.accentPrimary,
                                  ),
                                ),
                              ),
                            ),
                        ],
                      ],
                    ),
                  ),
                ],
                const SizedBox(height: 20),
                Row(
                  children: [
                    Icon(
                      Icons.history,
                      size: 16,
                      color: AppTheme.textSecondary,
                    ),
                    const SizedBox(width: 8),
                    Text(
                      context.l10n.scoutHistory,
                      style: TextStyle(
                        fontWeight: FontWeight.w600,
                        fontSize: TypographyTokens.body,
                        color: AppTheme.textPrimary,
                      ),
                    ),
                    if (detail.value?['history'] is List &&
                        (detail.value!['history'] as List).isNotEmpty) ...[
                      const SizedBox(width: 8),
                      Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 7,
                          vertical: 2,
                        ),
                        decoration: BoxDecoration(
                          color: AppTheme.surface3,
                          borderRadius: BorderRadius.circular(99),
                        ),
                        child: Text(
                          '${(detail.value!['history'] as List).length}',
                          style: TextStyle(
                            fontSize: TypographyTokens.micro,
                            fontWeight: FontWeight.w600,
                            color: AppTheme.textSecondary,
                          ),
                        ),
                      ),
                    ],
                  ],
                ),
                const SizedBox(height: 10),
                detail.when(
                  loading: () => const Padding(
                    padding: EdgeInsets.symmetric(vertical: 12),
                    child: LinearProgressIndicator(),
                  ),
                  error: (e, _) => Container(
                    padding: const EdgeInsets.all(14),
                    decoration: DesignTokens.cardDecoration(
                      dark,
                      surface: AppTheme.surface2,
                    ),
                    child: Text(
                      context.l10n.scoutHistoryOffline,
                      style: TextStyle(
                        fontSize: 13,
                        color: AppTheme.textSecondary,
                      ),
                    ),
                  ),
                  data: (data) {
                    final rows = (data['history'] as List? ?? [])
                        .whereType<Map>()
                        .toList();
                    return Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        if (data['stale'] == true)
                          Padding(
                            padding: const EdgeInsets.only(bottom: 10),
                            child: Text(
                              context.l10n.scoutStale,
                              style: TextStyle(
                                fontSize: TypographyTokens.secondary,
                                color: AppTheme.warning,
                              ),
                            ),
                          ),
                        if (rows.isEmpty)
                          Container(
                            width: double.infinity,
                            padding: const EdgeInsets.all(14),
                            decoration: BoxDecoration(
                              color: AppTheme.surface2,
                              borderRadius: BorderRadius.circular(12),
                              border: DesignTokens.hairlineBorder(dark),
                            ),
                            child: Text(
                              context.l10n.scoutNoHistory,
                              style: TextStyle(
                                fontSize: 13,
                                color: AppTheme.textSecondary,
                              ),
                            ),
                          )
                        else
                          DecoratedBox(
                            decoration: BoxDecoration(
                              borderRadius: BorderRadius.circular(12),
                              boxShadow: ShadowTokens.level1(dark),
                            ),
                            child: Material(
                              color: AppTheme.surface2,
                              shape: RoundedRectangleBorder(
                                borderRadius: BorderRadius.circular(12),
                                side: DesignTokens.hairlineSide(dark),
                              ),
                              clipBehavior: Clip.antiAlias,
                              child: Theme(
                                data: Theme.of(context)
                                    .copyWith(dividerColor: Colors.transparent),
                                child: Column(
                                  children: [
                                    for (final (i, o) in rows.indexed) ...[
                                      if (i > 0)
                                        Divider(
                                          height: 1,
                                          thickness: 0.5,
                                          color: dark
                                              ? Colors.white.withValues(
                                                  alpha: 0.06,
                                                )
                                              : const Color(0xFF1E2638)
                                                    .withValues(alpha: 0.06),
                                        ),
                                      _HistorySnapshotTile(
                                        snapshot: o,
                                        isLatest: i == 0,
                                        dark: dark,
                                      ),
                                    ],
                                  ],
                                ),
                              ),
                            ),
                          ),
                        if (data['next'] != null)
                          Padding(
                            padding: const EdgeInsets.only(top: 10),
                            child: Center(
                              child: TextButton(
                                onPressed: () async {
                                  try {
                                    await ref
                                        .read(
                                          scoutProductDetailProvider(product.id)
                                              .notifier,
                                        )
                                        .more();
                                  } catch (e) {
                                    if (context.mounted) {
                                      FeedbackToast.of(context).show(
                                        SnackBar(
                                          content: Text(
                                            context.errorMessage(
                                              context.l10n.scoutLoadMore,
                                              e,
                                            ),
                                          ),
                                        ),
                                      );
                                    }
                                  }
                                },
                                child: Text(context.l10n.scoutLoadMore),
                              ),
                            ),
                          ),
                      ],
                    );
                  },
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _DetailSectionCard extends StatelessWidget {
  final bool dark;
  final IconData icon;
  final Color iconColor;
  final String title;
  final TextStyle? titleStyle;
  final Widget child;
  const _DetailSectionCard({
    required this.dark,
    required this.icon,
    required this.iconColor,
    required this.title,
    this.titleStyle,
    required this.child,
  });

  @override
  Widget build(BuildContext context) {
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.all(14),
      decoration: DesignTokens.cardDecoration(dark, surface: AppTheme.surface2),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(icon, size: 15, color: iconColor),
              const SizedBox(width: 7),
              Expanded(
                child: Text(
                  title,
                  style:
                      titleStyle ??
                      TextStyle(
                        fontSize: TypographyTokens.body,
                        fontWeight: FontWeight.w600,
                        color: AppTheme.textPrimary,
                      ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 10),
          child,
        ],
      ),
    );
  }
}

class _DetailFactChip extends StatelessWidget {
  final _ProductFact fact;
  final bool dark;
  const _DetailFactChip({required this.fact, required this.dark});

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 7),
      decoration: BoxDecoration(
        color: AppTheme.surface2,
        borderRadius: BorderRadius.circular(8),
        border: DesignTokens.hairlineBorder(dark),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(
            fact.icon,
            size: DesignTokens.iconMicro,
            color: AppTheme.accentPrimary,
          ),
          const SizedBox(width: 6),
          Flexible(
            child: Text(
              fact.label,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                fontSize: TypographyTokens.micro,
                color: AppTheme.textTertiary,
              ),
            ),
          ),
          const SizedBox(width: 6),
          Flexible(
            child: Text(
              fact.value,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                fontSize: 13,
                fontWeight: FontWeight.w600,
                color: AppTheme.textPrimary,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _HistorySnapshotTile extends StatelessWidget {
  final Map snapshot;
  final bool isLatest;
  final bool dark;
  const _HistorySnapshotTile({
    required this.snapshot,
    required this.isLatest,
    required this.dark,
  });

  @override
  Widget build(BuildContext context) {
    final payload = snapshot['payload'];
    final summary = payload is Map
        ? payload.entries
              .where(
                (e) =>
                    e.value is num &&
                    const {
                      'rank',
                      'rating',
                      'ratings_average',
                      'rating_count',
                      'ratings_count',
                      'stargazers_count',
                      'forks_count',
                      'price_cents',
                    }.contains('${e.key}'),
              )
              .take(4)
              .map((e) {
                final k = '${e.key}';
                final v = k == 'price_cents' && e.value is num
                    ? '${payload['currency_code'] ?? ''} ${((e.value as num) / 100).toStringAsFixed(2)}'
                          .trim()
                    : '${e.value}';
                return '${_fieldLabel(context, k)} $v';
              })
              .join(' · ')
        : '';
    return ListTileTheme.merge(
      minLeadingWidth: 12,
      horizontalTitleGap: 10,
      child: ExpansionTile(
        tilePadding: const EdgeInsets.symmetric(horizontal: 14, vertical: 2),
        childrenPadding: const EdgeInsets.fromLTRB(14, 0, 14, 14),
        leading: Padding(
          padding: const EdgeInsets.only(top: 2),
          child: Container(
            width: 7,
            height: 7,
            decoration: BoxDecoration(
              shape: BoxShape.circle,
              color: isLatest
                  ? AppTheme.accentPrimary
                  : AppTheme.textTertiary.withValues(alpha: 0.6),
            ),
          ),
        ),
        title: Text(
          _exactTime('${snapshot['taken_at']}'),
          style: TextStyle(
            fontSize: 13,
            fontWeight: isLatest ? FontWeight.w600 : FontWeight.w500,
            color: AppTheme.textPrimary,
          ),
        ),
        subtitle: summary.isNotEmpty
            ? Text(
                summary,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(
                  fontSize: TypographyTokens.micro,
                  color: AppTheme.textTertiary,
                ),
              )
            : null,
        children: [
          Container(
            width: double.infinity,
            padding: const EdgeInsets.all(12),
            decoration: BoxDecoration(
              color: AppTheme.surface1.withValues(alpha: dark ? 0.75 : 0.95),
              borderRadius: BorderRadius.circular(8),
              border: DesignTokens.hairlineBorder(dark),
            ),
            child: SelectableText(
              const JsonEncoder.withIndent('  ').convert(payload),
              style: TextStyle(
                fontSize: TypographyTokens.secondary,
                height: 1.5,
                fontFamily: 'monospace',
                color: AppTheme.textSecondary,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _ScoutTrendPainter extends CustomPainter {
  final List<(double, double)> values;
  final Color color;
  _ScoutTrendPainter(this.values, this.color);
  @override
  void paint(Canvas canvas, Size size) {
    if (values.length < 2) return;
    final start = values.first.$1, end = values.last.$1;
    final min = values.map((v) => v.$2).reduce((a, b) => a < b ? a : b),
        max = values.map((v) => v.$2).reduce((a, b) => a > b ? a : b);
    final points = <Offset>[];
    for (final v in values) {
      final x = (v.$1 - start) / (end == start ? 1 : end - start) * size.width;
      final y = max == min
          ? size.height / 2
          : size.height - (v.$2 - min) / (max - min) * (size.height - 10) - 5;
      points.add(Offset(x, y));
    }
    final linePath = Path()..moveTo(points.first.dx, points.first.dy);
    for (final p in points.skip(1)) {
      linePath.lineTo(p.dx, p.dy);
    }
    final fillPath = Path.from(linePath)
      ..lineTo(points.last.dx, size.height)
      ..lineTo(points.first.dx, size.height)
      ..close();
    canvas.drawPath(
      fillPath,
      Paint()
        ..shader = LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: [color.withValues(alpha: 0.24), color.withValues(alpha: 0.0)],
        ).createShader(Rect.fromLTWH(0, 0, size.width, size.height)),
    );
    canvas.drawPath(
      linePath,
      Paint()
        ..color = color
        ..strokeWidth = 2
        ..strokeCap = StrokeCap.round
        ..strokeJoin = StrokeJoin.round
        ..style = PaintingStyle.stroke,
    );
    final dotPaint = Paint()..color = color;
    canvas.drawCircle(points.first, 2.5, dotPaint);
    canvas.drawCircle(points.last, 3, dotPaint);
  }

  @override
  bool shouldRepaint(_ScoutTrendPainter old) =>
      old.values != values || old.color != color;
}
