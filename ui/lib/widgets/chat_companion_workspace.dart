import 'dart:async';
import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../l10n/localization.dart';
import '../providers/conversation_provider.dart';
import '../providers/state_holder.dart';
import '../theme/app_theme.dart';
import '../theme/design_tokens.dart';
import 'adaptive_panel.dart';

/// Active companion panel identifier (e.g. 'todos', 'goals', 'review:...'),
/// or null when no companion panel is currently presented.
final activeCompanionIdProvider =
    NotifierProvider<StateHolder<String?>, String?>(
      () => StateHolder<String?>(null),
    );

/// Only a mounted conversation workspace registers a host. Other screens keep
/// their existing modal presentation, including the mobile title-bar entries.
final _hostProvider = Provider((ref) => _CompanionHost());

class _CompanionHost {
  Future<void> Function(_PanelRequest)? open;
  bool Function()? available;
}

class _PanelRequest {
  _PanelRequest(this.id, this.title, this.builder);
  final String id;
  final String Function(BuildContext) title;
  final Widget Function(BuildContext, bool embedded) builder;
  final done = Completer<void>();
  void complete() {
    if (!done.isCompleted) done.complete();
  }
}

Future<void> showChatCompanion(
  BuildContext context, {
  required String id,
  required String Function(BuildContext) title,
  required Widget Function(BuildContext, bool embedded) builder,
}) async {
  final request = _PanelRequest(id, title, builder);
  final host = ProviderScope.containerOf(
    context,
    listen: false,
  ).read(_hostProvider);
  if (host.open != null && host.available?.call() == true) {
    await host.open!(request);
  } else {
    await showPanelSheet<void>(
      context,
      sheet: (context) => AdaptivePanelSheet(
        title: title(context),
        maxHeightFactor: 0.85,
        builder: (context) => builder(context, false),
      ),
    );
  }
}

/// The chat always stays in the first Row child. A single keyed panel moves
/// between the side and bottom layouts, preserving forms across window resize.
class ChatCompanionWorkspace extends ConsumerStatefulWidget {
  const ChatCompanionWorkspace({super.key, required this.child});
  final Widget child;

  @override
  ConsumerState<ChatCompanionWorkspace> createState() =>
      _ChatCompanionWorkspaceState();
}

class _ChatCompanionWorkspaceState
    extends ConsumerState<ChatCompanionWorkspace> {
  final _panelKey = GlobalKey();
  late final _CompanionHost _host;
  late final Future<void> Function(_PanelRequest) _openCallback;
  _PanelRequest? _request;
  final List<_PanelRequest> _history = [];
  FocusNode? _previousFocus;

  @override
  void initState() {
    super.initState();
    _host = ref.read(_hostProvider);
    _openCallback = _open;
    _host.open = _openCallback;
    _host.available = () =>
        mounted && ModalRoute.of(context)?.isCurrent == true;
  }

  Future<void> _open(_PanelRequest request) async {
    // Mobile opens the standard route, with its usual back/gesture behavior.
    if (isMobilePanel) {
      await showPanelSheet<void>(
        context,
        sheet: (context) => AdaptivePanelSheet(
          title: request.title(context),
          maxHeightFactor: 0.85,
          builder: (context) => request.builder(context, false),
        ),
      );
      return;
    }
    if (_request?.id == request.id) {
      _close();
      return;
    }
    if (_request == null) _previousFocus = FocusManager.instance.primaryFocus;
    if (_request != null) {
      _history.removeWhere((item) => item.id == request.id);
      _history.add(_request!);
      if (_history.length > 5) _history.removeAt(0);
    }
    setState(() => _request = request);
    ref.read(activeCompanionIdProvider.notifier).set(request.id);
    await request.done.future;
  }

  void _popHistory() {
    if (_history.isEmpty) return;
    final previous = _history.removeLast();
    setState(() => _request = previous);
    ref.read(activeCompanionIdProvider.notifier).set(previous.id);
  }

  void _close() {
    if (_request == null) return;
    _request!.complete();
    for (final item in _history) {
      item.complete();
    }
    _history.clear();
    setState(() => _request = null);
    ref.read(activeCompanionIdProvider.notifier).set(null);
    final previous = _previousFocus;
    _previousFocus = null;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && previous?.context != null) previous!.requestFocus();
    });
  }

  @override
  void dispose() {
    if (identical(_host.open, _openCallback)) {
      _host.open = null;
      _host.available = null;
    }
    _request?.complete();
    for (final item in _history) {
      item.complete();
    }
    _history.clear();
    super.dispose();
  }

  IconData _panelIcon(String id) {
    if (id == 'todos') return Icons.check_circle_outline_rounded;
    if (id == 'goals') return Icons.flag_outlined;
    if (id == 'scout') return Icons.explore_outlined;
    if (id.startsWith('wiki:')) return Icons.article_outlined;
    if (id.startsWith('review:')) return Icons.rule_rounded;
    return Icons.layers_outlined;
  }

  Widget _panel(_PanelRequest request) {
    final dark = Theme.of(context).brightness == Brightness.dark;
    final headerBg = Color.lerp(
      AppTheme.surface1,
      AppTheme.accentPrimary,
      dark ? 0.10 : 0.045,
    );
    return Material(
      key: _panelKey,
      color: Colors.transparent,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          DecoratedBox(
            decoration: BoxDecoration(color: headerBg),
            child: Padding(
              padding: const EdgeInsets.fromLTRB(14, 10, 8, 10),
              child: Row(
                children: [
                  if (_history.isNotEmpty) ...[
                    IconButton(
                      tooltip: context.l10n.backToList,
                      onPressed: _popHistory,
                      icon: const Icon(Icons.arrow_back_ios_new, size: 14),
                      visualDensity: VisualDensity.compact,
                    ),
                    const SizedBox(width: 4),
                  ] else ...[
                    Icon(
                      _panelIcon(request.id),
                      size: 16,
                      color: AppTheme.accentInk,
                    ),
                    const SizedBox(width: 8),
                  ],
                  Expanded(
                    child: Text(
                      request.title(context),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: Theme.of(context).textTheme.titleSmall?.copyWith(
                        fontWeight: FontWeight.w600,
                        fontSize: TypographyTokens.title,
                        color: AppTheme.textPrimary,
                      ),
                    ),
                  ),
                  IconButton(
                    tooltip: context.l10n.close,
                    onPressed: _close,
                    icon: Icon(
                      Icons.close,
                      size: 18,
                      color: AppTheme.textSecondary,
                    ),
                    visualDensity: VisualDensity.compact,
                  ),
                ],
              ),
            ),
          ),
          Divider(
            height: 1,
            color: AppTheme.boundaryColor.withValues(alpha: dark ? 0.6 : 0.85),
          ),
          Flexible(
            child: KeyedSubtree(
              key: ValueKey(request.id),
              child: request.builder(context, true),
            ),
          ),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    ref.listen(selectedConversationIdProvider, (previous, next) {
      if (previous != next) _close();
    });
    final dark = Theme.of(context).brightness == Brightness.dark;
    return PopScope(
      canPop: _request == null,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) _close();
      },
      child: FocusScope(
        autofocus: true,
        onKeyEvent: (_, event) {
          if (_request != null &&
              event is KeyDownEvent &&
              event.logicalKey == LogicalKeyboardKey.escape) {
            _close();
            return KeyEventResult.handled;
          }
          return KeyEventResult.ignored;
        },
        child: LayoutBuilder(
          builder: (context, constraints) {
            final wide = constraints.maxWidth >= 840;
            final request = _request;
            return Stack(
              fit: StackFit.expand,
              children: [
                Positioned.fill(
                  child: ExcludeFocus(
                    excluding: !wide && request != null,
                    child: widget.child,
                  ),
                ),
                if (wide && request != null)
                  Positioned(
                    top: 54,
                    right: 16,
                    child: ConstrainedBox(
                      constraints: BoxConstraints(
                        maxWidth: 400,
                        minWidth: 340,
                        maxHeight: math.min(540, constraints.maxHeight - 74),
                      ),
                      child: DecoratedBox(
                        decoration: BoxDecoration(
                          color: AppTheme.surface1,
                          borderRadius: BorderRadius.circular(14),
                          boxShadow: ShadowTokens.overlay(dark),
                        ),
                        child: DecoratedBox(
                          position: DecorationPosition.foreground,
                          decoration: BoxDecoration(
                            borderRadius: BorderRadius.circular(14),
                            border: Border.all(
                              color: dark
                                  ? AppTheme.boundaryColor.withValues(
                                      alpha: 0.8,
                                    )
                                  : Color.lerp(
                                      AppTheme.boundaryColor,
                                      AppTheme.textSecondary,
                                      0.20,
                                    )!,
                              width: 1,
                            ),
                          ),
                          child: ClipRRect(
                            borderRadius: BorderRadius.circular(14),
                            child: _panel(request),
                          ),
                        ),
                      ),
                    ),
                  ),
                if (!wide && request != null) ...[
                  ModalBarrier(
                    key: const ValueKey("companion-modal-barrier"),
                    color: ShadowTokens.barrierColor(dark),
                    dismissible: true,
                    onDismiss: _close,
                  ),
                  Align(
                    alignment: Alignment.bottomCenter,
                    child: SizedBox(
                      height: constraints.maxHeight * 0.85,
                      width: double.infinity,
                      child: DecoratedBox(
                        decoration: BoxDecoration(
                          color: AppTheme.surface1,
                          borderRadius: const BorderRadius.vertical(
                            top: Radius.circular(16),
                          ),
                          boxShadow: ShadowTokens.overlay(dark),
                        ),
                        child: DecoratedBox(
                          position: DecorationPosition.foreground,
                          decoration: BoxDecoration(
                            borderRadius: const BorderRadius.vertical(
                              top: Radius.circular(16),
                            ),
                            border: Border.all(
                              color: dark
                                  ? AppTheme.boundaryColor.withValues(
                                      alpha: 0.8,
                                    )
                                  : Color.lerp(
                                      AppTheme.boundaryColor,
                                      AppTheme.textSecondary,
                                      0.20,
                                    )!,
                              width: 1,
                            ),
                          ),
                          child: ClipRRect(
                            borderRadius: const BorderRadius.vertical(
                              top: Radius.circular(16),
                            ),
                            child: _panel(request),
                          ),
                        ),
                      ),
                    ),
                  ),
                ],
              ],
            );
          },
        ),
      ),
    );
  }
}
