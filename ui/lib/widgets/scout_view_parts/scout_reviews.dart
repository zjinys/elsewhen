part of '../scout_view.dart';

class _PlatformReviewCollector extends ConsumerStatefulWidget {
  const _PlatformReviewCollector({
    required this.instance,
    required this.product,
    required this.existing,
    required this.persistedIds,
  });
  final String instance, product;
  final List<Map<String, dynamic>> existing;
  final Set<String> persistedIds;
  @override
  ConsumerState<_PlatformReviewCollector> createState() =>
      _PlatformReviewCollectorState();
}

class _PlatformReviewCollectorState
    extends ConsumerState<_PlatformReviewCollector> {
  final _country = TextEditingController(text: 'us');
  late final Future<Map<String, dynamic>> _history;
  Map<String, dynamic>? _batch;
  final _selected = <String>{};
  bool _busy = false;
  String? _error;
  int _retryAt = 0;
  @override
  void initState() {
    super.initState();
    _history = ref
        .read(scoutResearchRepositoryProvider)
        .evidenceCoverage(widget.instance, widget.product);
  }

  @override
  void dispose() {
    _country.dispose();
    super.dispose();
  }

  Map<String, dynamic>? _candidate(Map<String, dynamic> review) {
    if (widget.existing.any(
      (old) =>
          old['id'] == review['id'] ||
          (old['source_key'] == review['source_key'] &&
              old['content_hash'] == review['content_hash'] &&
              old['facts']?['rating'] == review['facts']?['rating']),
    )) {
      return null;
    }
    final old = widget.existing
        .where((m) => m['source_key'] == review['source_key'])
        .firstOrNull;
    return {
      ...review,
      'platform_capture': {'request_id': _batch!['request_id']},
      if (old != null && widget.persistedIds.contains(old['id']))
        'replaces': {'id': old['id'], 'content_hash': old['content_hash']},
      if (old != null &&
          !widget.persistedIds.contains(old['id']) &&
          old['replaces'] != null)
        'replaces': old['replaces'],
    };
  }

  List<Map<String, dynamic>> get _reviews => (_batch?['reviews'] as List? ?? [])
      .whereType<Map>()
      .map((m) => Map<String, dynamic>.from(m))
      .toList();
  List<Map<String, dynamic>> get _chosen => _reviews
      .where((r) => _selected.contains(r['id']))
      .map(_candidate)
      .whereType<Map<String, dynamic>>()
      .toList();
  bool _fits(List<Map<String, dynamic>> chosen) {
    final replaced = chosen.map((m) => (m['replaces'] as Map?)?['id']).toSet();
    return widget.existing.where((m) => !replaced.contains(m['id'])).length +
            chosen.length <=
        20;
  }

  void _showBatch(Map<String, dynamic> batch) {
    _batch = batch;
    _selected.clear();
    _country.text = '${batch['country'] ?? _country.text}';
    final wait = batch['retry_after'] as int?;
    if (wait != null) {
      _retryAt = DateTime.now().millisecondsSinceEpoch + wait * 1000;
    }
  }

  Future<void> _fetch(int page) async {
    if (!RegExp(r'^[a-z]{2}$').hasMatch(_country.text.trim())) {
      setState(() => _error = context.l10n.scoutReviewCountryInvalid);
      return;
    }
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final result = await ref
          .read(scoutResearchRepositoryProvider)
          .collectReviews(
            widget.instance,
            widget.product,
            _country.text.trim(),
            page,
          );
      if (mounted) {
        setState(() {
          if (result['status'] == 'limited' || result['status'] == 'failed') {
            _error =
                '${_collectionStatus(context, result['status'])} ${result['error'] ?? ''}';
            if (result['retry_after'] is int) {
              _retryAt =
                  DateTime.now().millisecondsSinceEpoch +
                  (result['retry_after'] as int) * 1000;
              _error =
                  '$_error · ${context.l10n.scoutReviewWait('${DateTime.fromMillisecondsSinceEpoch(_retryAt).toLocal()}')}';
            }
          } else {
            _showBatch(result);
          }
        });
      }
    } catch (e) {
      if (mounted) {
        setState(
          () => _error = context.errorMessage(
            context.l10n.scoutCollectReviews,
            e,
          ),
        );
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) => AlertDialog(
    title: Text(context.l10n.scoutCollectReviews),
    content: SizedBox(
      width: 650,
      child: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(context.l10n.scoutReviewsHelp),
            TextField(
              controller: _country,
              enabled: !_busy,
              maxLength: 2,
              decoration: InputDecoration(
                labelText: context.l10n.scoutReviewCountry,
              ),
            ),
            TextButton(
              onPressed: _busy ? null : () => _fetch(1),
              child: Text(context.l10n.scoutReviewsFirstPage),
            ),
            if (_busy) const LinearProgressIndicator(),
            if (_error != null) SelectableText(_error!),
            FutureBuilder<Map<String, dynamic>>(
              future: _history,
              builder: (context, snapshot) => ExpansionTile(
                title: Text(context.l10n.scoutCollectionHistory),
                children: [
                  if (snapshot.hasError)
                    Text(context.l10n.scoutCollectionHistoryUnavailable),
                  for (final item
                      in (snapshot.data?['requests'] as List? ?? []))
                    if (item['result']?['kind'] == 'platform-reviews')
                      ListTile(
                        title: Text(
                          '${item['result']['country']} · ${context.l10n.scoutReviewPage('${item['result']['page']}')}',
                        ),
                        subtitle: Text('${item['result']['observed_at']}'),
                        trailing: TextButton(
                          onPressed: _busy
                              ? null
                              : () => setState(
                                  () => _showBatch(
                                    Map<String, dynamic>.from(
                                      item['result'] as Map,
                                    ),
                                  ),
                                ),
                          child: Text(context.l10n.scoutReuseCapture),
                        ),
                      ),
                ],
              ),
            ),
            if (_batch != null) ...[
              SelectableText(_collectionStatus(context, _batch!['status'])),
              if (_batch!['error'] != null)
                SelectableText('${_batch!['error']}'),
              if (_batch!['retry_after'] != null)
                Text(
                  context.l10n.scoutReviewWait(
                    '${DateTime.fromMillisecondsSinceEpoch(_retryAt).toLocal()}',
                  ),
                ),
              if (_batch!['page'] != null)
                Text(context.l10n.scoutReviewPage('${_batch!['page']}')),
              if (_batch!['skipped'] != null)
                Text(context.l10n.scoutReviewSkipped('${_batch!['skipped']}')),
              if (_reviews.isNotEmpty)
                TextButton(
                  onPressed: _busy
                      ? null
                      : () => setState(() {
                          _selected.clear();
                          for (final review in _reviews) {
                            if (_candidate(review) != null) {
                              _selected.add(review['id'] as String);
                              if (!_fits(_chosen)) {
                                _selected.remove(review['id']);
                              }
                            }
                          }
                        }),
                  child: Text(context.l10n.scoutReviewsSelectAvailable),
                ),
              for (final review in _reviews)
                CheckboxListTile(
                  value: _selected.contains(review['id']),
                  onChanged: _busy || _candidate(review) == null
                      ? null
                      : (value) => setState(() {
                          if (value == true) {
                            _selected.add(review['id'] as String);
                            if (!_fits(_chosen)) _selected.remove(review['id']);
                          } else {
                            _selected.remove(review['id']);
                          }
                        }),
                  title: SelectableText(
                    '${review['author']} · ${review['facts']['rating']}/5',
                  ),
                  subtitle: SelectableText(
                    '${review['body']}\n${review['published_at']}',
                  ),
                ),
              if (_batch!['next_page'] is int)
                TextButton(
                  onPressed: _busy || _selected.isNotEmpty
                      ? null
                      : () {
                          _country.text = '${_batch!['country']}';
                          _fetch(_batch!['next_page'] as int);
                        },
                  child: Text(context.l10n.scoutReviewsNextPage),
                ),
            ],
          ],
        ),
      ),
    ),
    actions: [
      TextButton(
        onPressed: _busy ? null : () => Navigator.pop(context),
        child: Text(context.l10n.cancel),
      ),
      TextButton(
        onPressed: _busy || _chosen.isEmpty
            ? null
            : () => Navigator.pop(context, _chosen),
        child: Text(context.l10n.scoutReviewsAddSelected),
      ),
    ],
  );
}
