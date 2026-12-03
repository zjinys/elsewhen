part of '../message_area.dart';

//! 底部消息输入区。

class _MessageInput extends ConsumerStatefulWidget {
  const _MessageInput({required this.onMessageSent});

  final VoidCallback onMessageSent;

  @override
  ConsumerState<_MessageInput> createState() => _MessageInputState();
}

class _MessageInputState extends ConsumerState<_MessageInput> {
  final _controller = TextEditingController();
  final _focusNode = FocusNode();
  bool _isSubmitting = false;
  bool _showInputGuide = false;
  bool _recordMode = false;
  String? _completionMarker;
  String _completionQuery = '';
  String? _pendingSubmissionText;
  String? _pendingSubmissionKey;
  bool _restoringDraft = false;

  String _submissionKeyFor(String text) {
    if (_pendingSubmissionText == text && _pendingSubmissionKey != null) {
      return _pendingSubmissionKey!;
    }
    final random = Random.secure();
    final key =
        'ui-${DateTime.now().microsecondsSinceEpoch}-'
        '${random.nextInt(1 << 32).toRadixString(16)}';
    _pendingSubmissionText = text;
    _pendingSubmissionKey = key;
    return key;
  }

  @override
  void initState() {
    super.initState();
    _restoreDraft(ref.read(selectedConversationIdProvider), notify: false);
    _controller.addListener(_onControllerChanged);
    // 回车直接提交（多行输入下 onSubmitted 不触发，需在焦点节点拦 Enter）
    _focusNode.onKeyEvent = (node, event) {
      final isEnter = event.logicalKey == LogicalKeyboardKey.enter;
      final isShift = HardwareKeyboard.instance.isShiftPressed;
      if (event is KeyDownEvent && isEnter && !isShift) {
        _handleSubmit();
        return KeyEventResult.handled;
      }
      return KeyEventResult.ignored;
    };
  }

  @override
  void dispose() {
    _controller.removeListener(_onControllerChanged);
    _controller.dispose();
    _focusNode.dispose();
    super.dispose();
  }

  void _restoreDraft(String? conversationId, {bool notify = true}) {
    final draft = conversationId == null
        ? const ConversationInputDraft()
        : ref.read(conversationDraftProvider.notifier).draftOf(conversationId);
    final length = draft.text.length;
    final selection = draft.selection.isValid
        ? TextSelection(
            baseOffset: draft.selection.baseOffset.clamp(0, length),
            extentOffset: draft.selection.extentOffset.clamp(0, length),
          )
        : TextSelection.collapsed(offset: length);
    _restoringDraft = true;
    try {
      _controller.value = TextEditingValue(
        text: draft.text,
        selection: selection,
      );
    } finally {
      _restoringDraft = false;
    }
    _recordMode = draft.recordMode;
    _completionMarker = null;
    _completionQuery = '';
    _pendingSubmissionText = null;
    _pendingSubmissionKey = null;
    if (notify && mounted) {
      setState(() {});
    }
  }

  void _onControllerChanged() {
    if (!_restoringDraft) {
      final conversationId = ref.read(selectedConversationIdProvider);
      if (conversationId != null) {
        ref
            .read(conversationDraftProvider.notifier)
            .saveValue(
              conversationId,
              text: _controller.text,
              selection: _controller.selection,
            );
      }
    }
    _updateCompletion();
  }

  void _updateCompletion() {
    final cursor = _controller.selection.baseOffset;
    if (cursor < 0 || cursor > _controller.text.length) return;
    final beforeCursor = _controller.text.substring(0, cursor);
    final match = RegExp(r'(?:^|\s)([@#])([^\s@#]*)$').firstMatch(beforeCursor);
    final marker = match?.group(1);
    final query = match?.group(2) ?? '';
    if (marker == _completionMarker && query == _completionQuery) return;
    setState(() {
      _completionMarker = marker;
      _completionQuery = query;
    });
  }

  void _applyCompletion(String title) {
    final cursor = _controller.selection.baseOffset;
    final marker = _completionMarker;
    if (cursor < 0 || marker == null) return;
    final replacementStart = cursor - _completionQuery.length - 1;
    final next = _controller.text.replaceRange(
      replacementStart,
      cursor,
      '$marker$title ',
    );
    final nextCursor = replacementStart + marker.length + title.length + 1;
    _controller.value = TextEditingValue(
      text: next,
      selection: TextSelection.collapsed(offset: nextCursor),
    );
    _focusNode.requestFocus();
  }

  void _showError(String message) {
    if (!mounted) return;
    FeedbackToast.of(context).show(
      SnackBar(
        content: Text(message),
        backgroundColor: const Color(0xFFB91C1C),
        behavior: SnackBarBehavior.floating,
        shape: const RoundedRectangleBorder(
          borderRadius: BorderRadius.all(Radius.circular(999)),
        ),
      ),
    );
  }

  void _insertGuideExample(String selection) {
    _controller.text = selection;
    _controller.selection = TextSelection.collapsed(offset: selection.length);
    setState(() => _showInputGuide = false);
    _focusNode.requestFocus();
  }

  Future<void> _pickDirectoryForImport() async {
    final path = await FilePicker.getDirectoryPath(
      dialogTitle: context.l10n.chooseDirectory,
    );
    if (!mounted || path == null || path.trim().isEmpty) return;
    final prompt = context.l10n.importDirectoryPrompt(path);
    _controller
      ..text = prompt
      ..selection = TextSelection.collapsed(offset: prompt.length);
    _focusNode.requestFocus();
  }

  Future<void> _handleSubmit({
    ChatInputMode mode = ChatInputMode.generate,
  }) async {
    final rawText = _controller.text.trim();
    if (rawText.isEmpty || _isSubmitting) return;

    final isSlashPrefix = rawText.startsWith('//') || rawText.startsWith('>');
    final effectiveRecordOnly =
        _recordMode || isSlashPrefix || mode == ChatInputMode.recordOnly;
    final text = isSlashPrefix
        ? (rawText.startsWith('//')
              ? rawText.substring(2).trim()
              : rawText.substring(1).trim())
        : rawText;
    if (text.isEmpty) return;
    final recordOnly = effectiveRecordOnly;

    final conversationId = ref.read(selectedConversationIdProvider);
    if (conversationId == null) {
      _showError(context.l10n.selectConversation);
      return;
    }
    final repository = ref.read(conversationRepositoryProvider);
    final running =
        ref.read(aiGeneratingProvider).contains(conversationId) ||
        (repository.supportsChatRuns &&
            ref.read(chatRunControllerProvider(conversationId)).state.busy);
    if (running && !repository.supportsChatQueue && !recordOnly) return;
    // Bind the displayed run before saving. If it finishes during the save,
    // Rust preserves the input without silently steering a different run.
    final targetRun = repository.supportsChatRuns
        ? ref.read(chatRunControllerProvider(conversationId)).state.run
        : null;
    if (mode == ChatInputMode.supplement &&
        (targetRun == null || !chatRunIsActive(targetRun.status))) {
      _showError(context.l10n.noSupplementTask);
      return;
    }

    setState(() => _isSubmitting = true);
    final submissionKey = _submissionKeyFor(text);
    final draftNotifier = ref.read(conversationDraftProvider.notifier);
    String? inputMessageId;

    try {
      final topic = explicitTopicName(text);
      if (topic != null && !recordOnly && !running) {
        await _enterTopic(topic);
        draftNotifier.clearText(conversationId);
        if (mounted) _controller.clear();
        _pendingSubmissionText = null;
        _pendingSubmissionKey = null;
        return;
      }
      final uri = Uri.tryParse(text);
      final isUrl =
          uri != null &&
          (uri.scheme == 'http' || uri.scheme == 'https') &&
          uri.host.isNotEmpty &&
          !text.contains(RegExp(r'\s'));
      if (isUrl && !recordOnly && !running) {
        await _routeUrlToImportPreview(text, submissionKey);
        draftNotifier.clearText(conversationId);
        if (mounted) _controller.clear();
        _pendingSubmissionText = null;
        _pendingSubmissionKey = null;
        return;
      }
      final repo = ref.read(conversationRepositoryProvider);
      // 先把用户消息写入库（不依赖 AI）；返回的消息 id 是后续 AI 生成的
      // 输入锚点（chat run 绑定 inputMessageId，失败重试也钉在这条消息上）。
      final sentMessage = await repo.sendMessage(
        conversationId,
        text,
        idempotencyKey: submissionKey,
      );
      inputMessageId = sentMessage.id;
      draftNotifier.clearText(conversationId);
      if (!mounted) return;

      // 新消息发出，清掉该会话之前的临时错误提示
      clearConversationNotices(ref, conversationId);
      // 新的 user 消息取代了上一轮的失败目标：清掉标记，避免「重新生成」
      // 入口继续挂在那条已被后续消息取代的消息上（P9）。
      clearReplyFailed(ref, conversationId);
      if (mounted) setState(() {});

      _controller.clear();
      _pendingSubmissionText = null;
      _pendingSubmissionKey = null;
      ref.invalidate(messagesProvider);
      ref.invalidate(conversationsProvider);
      widget.onMessageSent();
    } catch (e) {
      // 写库失败：明确反馈（文字仍保留在输入框，可手动重发）
      _showError(context.errorMessage(context.l10n.send, e));
      return;
    } finally {
      if (mounted) {
        setState(() => _isSubmitting = false);
        // FocusNode 与 State 同生命周期：卸载后 requestFocus 会抛
        // "A FocusNode was used after being disposed"，必须与 mounted 同守卫。
        _focusNode.requestFocus();
      }
    }

    if (!mounted || recordOnly) return;
    if (repository.supportsChatQueue) {
      try {
        if (mode == ChatInputMode.supplement) {
          await repository.enqueueChatSupplement(
            conversationId,
            inputMessageId,
            targetRun!.id,
          );
        } else {
          await repository.scheduleChatInput(conversationId, inputMessageId);
          if (mounted) {
            await ref.read(chatRunControllerProvider(conversationId)).restore();
          }
        }
      } catch (_) {
        if (mounted) {
          _showError(context.l10n.savedButNotEligible);
        }
      }
      return;
    }
    // 接着触发 AI 分析生成回复（不阻塞输入，出错单独反馈）。
    // 「生成中」状态由 _generateAiReply 内部设置，确保 invalidate
    // 时列表仍在 data 分支（可渲染 notice），而非 AsyncLoading（空跑）。
    await _generateAiReply(conversationId, inputMessageId);
  }

  Future<void> _enterTopic(String title) async {
    final bridge = ref.read(storageRepositoryProvider) as RustBridgeRepository;
    final pages = ref.read(wikiPagesProvider).value ?? const [];
    WikiPageRef? existing;
    for (final page in pages) {
      if (page.kind == 'topic' &&
          page.title.toLowerCase() == title.toLowerCase()) {
        existing = page;
        break;
      }
    }
    final page =
        existing ??
        await bridge.saveTextPage(
          text: '# $title\n\n',
          title: title,
          tags: const ['topic'],
        );
    ref.invalidate(wikiPagesProvider);
    ref.read(sidebarTabProvider.notifier).set(SidebarTab.wiki);
    openWikiPageTab(ref, page);
    if (mounted) {
      FeedbackToast.of(context)
          .show(SnackBar(content: Text(context.l10n.enteredTopic(page.title))));
    }
  }

  Future<void> _routeUrlToImportPreview(
    String url,
    String idempotencyKey,
  ) async {
    final bridge = ref.read(storageRepositoryProvider) as RustBridgeRepository;
    final input = await bridge.beginUrlInput(
      url,
      idempotencyKey: idempotencyKey,
    );
    try {
      final kind = await bridge.guessImportKind(url);
      if (kind == 'tweet') {
        final existing = await bridge.findTweetSourcePage(url);
        if (existing != null) {
          await bridge.finishUrlInput(input.id, wikiPageSlug: existing.slug);
          ref.read(sidebarTabProvider.notifier).set(SidebarTab.wiki);
          openWikiPageTab(ref, existing);
          return;
        }
        final fetch = (await bridge.fetchTweet(url)).withInputRecord(input.id);
        ref.read(sidebarTabProvider.notifier).set(SidebarTab.wiki);
        openWikiTweetTab(ref, fetch);
      } else {
        final fetch = (await bridge.fetchImportUrl(url))
            .withInputRecord(input.id);
        ref.read(sidebarTabProvider.notifier).set(SidebarTab.wiki);
        openWikiImportFetchTab(ref, fetch);
      }
    } catch (_) {
      await bridge.finishUrlInput(input.id, failed: true);
      rethrow;
    }
  }

  Future<void> _generateAiReply(
    String conversationId,
    String inputMessageId,
  ) async {
    // The saved message is the request identity, never a later "latest" input.
    await runAiGeneration(
      ref,
      conversationId,
      inputMessageId: inputMessageId,
      strings: () => context.l10n,
      isMounted: () => mounted,
      onError: () {
        if (mounted) setState(() {});
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    // 输入框文字跟随对话流字号阶梯（原 14）。
    final scale = ref.watch(settingsProvider.select(chatTypeScaleOf));
    final selectedId = ref.watch(selectedConversationIdProvider);
    ref.listen(selectedConversationIdProvider, (prev, next) {
      if (prev == next) return;
      if (prev != null) {
        final notifier = ref.read(conversationDraftProvider.notifier);
        notifier.saveValue(
          prev,
          text: _controller.text,
          selection: _controller.selection,
        );
        notifier.setRecordMode(prev, _recordMode);
      }
      _restoreDraft(next);
    });
    // 「存为主题」预填：AI 气泡悬浮按钮写入 provider，这里填进输入框并聚焦。
    // 填一次即清空 provider（置 null），避免切会话/重建时重复填入。
    if (selectedId != null) {
      ref.listen(saveTopicDraftProvider(selectedId), (prev, next) {
        if (next != null) {
          _controller.text = next;
          _controller.selection = TextSelection.fromPosition(
            TextPosition(offset: next.length),
          );
          _focusNode.requestFocus();
          ref.read(saveTopicDraftProvider(selectedId).notifier).set(null);
        }
      });
      // 习惯问候「聊聊」预填：同上，填一次即清空，绝不自动发送。
      ref.listen(habitChatDraftProvider(selectedId), (prev, next) {
        if (next != null) {
          _controller.text = next;
          _controller.selection = TextSelection.fromPosition(
            TextPosition(offset: next.length),
          );
          _focusNode.requestFocus();
          ref.read(habitChatDraftProvider(selectedId).notifier).set(null);
        }
      });
    }
    final durableBusy =
        selectedId != null &&
        ref.watch(conversationRepositoryProvider).supportsChatRuns &&
        ref.watch(
          chatRunStateProvider(selectedId)
              .select((value) => value.value?.busy ?? true),
        );
    final isGenerating =
        selectedId != null &&
        (ref.watch(aiGeneratingProvider).contains(selectedId) || durableBusy);
    final queueEnabled = ref
        .watch(conversationRepositoryProvider)
        .supportsChatQueue;
    final busy = _isSubmitting || (isGenerating && !queueEnabled);
    final pages = ref.watch(wikiPagesProvider).value ?? const [];
    final completionPages = _completionMarker == null
        ? const <WikiPageRef>[]
        : pages
              .where((page) {
                final allowed = _completionMarker == '@'
                    ? page.kind == 'person'
                    : page.kind == 'topic' || page.kind == 'project';
                return allowed &&
                    page.status != 'archived' &&
                    page.title.toLowerCase().contains(
                      _completionQuery.toLowerCase(),
                    );
              })
              .take(6)
              .toList();

    return Container(
      // 输入胶囊已经承担了边界和层级；外层保持透明，避免底部出现一整块
      // 厚重的深色面板。上方多留一点空间，让生成状态和输入动作分成两层。
      padding: const EdgeInsets.fromLTRB(
        AppTheme.space4,
        AppTheme.space3,
        AppTheme.space4,
        AppTheme.space4,
      ),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (completionPages.isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(bottom: AppTheme.space2),
              child: _InputCompletionPanel(
                marker: _completionMarker!,
                pages: completionPages,
                onSelected: _applyCompletion,
              ),
            ),
          AnimatedSize(
            duration: const Duration(milliseconds: 160),
            curve: Curves.easeOut,
            child: _showInputGuide
                ? Padding(
                    padding: const EdgeInsets.only(bottom: AppTheme.space3),
                    child: _InputGuidePanel(onInsert: _insertGuideExample),
                  )
                : const SizedBox.shrink(),
          ),
          Padding(
            padding: const EdgeInsets.only(left: 4, bottom: 6),
            child: Row(
              children: [
                Material(
                  color: Colors.transparent,
                  borderRadius: BorderRadius.circular(12),
                  child: InkWell(
                    borderRadius: BorderRadius.circular(12),
                    onTap: () {
                      final next = !_recordMode;
                      setState(() => _recordMode = next);
                      if (selectedId != null) {
                        ref
                            .read(conversationDraftProvider.notifier)
                            .setRecordMode(selectedId, next);
                      }
                    },
                    child: Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 8,
                        vertical: 3,
                      ),
                      decoration: BoxDecoration(
                        color: _recordMode
                            ? AppTheme.accentPrimary.withValues(alpha: 0.14)
                            : Colors.transparent,
                        borderRadius: BorderRadius.circular(12),
                        border: Border.all(
                          color: _recordMode
                              ? AppTheme.accentPrimary.withValues(alpha: 0.35)
                              : AppTheme.surface3.withValues(alpha: 0.5),
                          width: 0.5,
                        ),
                      ),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Icon(
                            _recordMode
                                ? Icons.edit_note_rounded
                                : Icons.chat_bubble_outline_rounded,
                            size: 13,
                            color: _recordMode
                                ? AppTheme.accentPrimary
                                : AppTheme.textTertiary,
                          ),
                          const SizedBox(width: 4),
                          Text(
                            _recordMode
                                ? context.l10n.captureRecordMode
                                : context.l10n.captureChatMode,
                            style: TextStyle(
                              fontSize: 11,
                              fontWeight: _recordMode
                                  ? FontWeight.w600
                                  : FontWeight.normal,
                              color: _recordMode
                                  ? AppTheme.accentPrimary
                                  : AppTheme.textTertiary,
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
                if (!_recordMode) ...[
                  const SizedBox(width: 8),
                  Text(
                    context.l10n.capturePrefixHint,
                    style: TextStyle(
                      fontSize: 11,
                      color: AppTheme.textTertiary.withValues(alpha: 0.7),
                    ),
                  ),
                ],
              ],
            ),
          ),
          // 统一输入条组件（主对话 / 知识页 / 目标讨论共用同一套几何）。
          ComposerField(
            controller: _controller,
            focusNode: _focusNode,
            enabled: !_isSubmitting,
            hintText: isGenerating
                ? context.l10n.thinkingNext
                : (_recordMode
                      ? context.l10n.captureRecordHint
                      : context.l10n.inputMessage),
            hintStyle: TextStyle(fontSize: scale.input),
            textStyle: TextStyle(fontSize: scale.input),
            onSubmit: _handleSubmit,
            canSend: !busy,
            spinning: busy || (_isSubmitting && _controller.text.isEmpty),
            sendTooltip: _recordMode
                ? context.l10n.captureSave
                : (isGenerating && queueEnabled
                      ? context.l10n.queueNext
                      : context.l10n.send),
            leading: _showInputGuide
                ? IconButton(
                    tooltip: context.l10n.closeInputFormat,
                    icon: const Icon(Icons.close, size: 20),
                    color: AppTheme.textSecondary,
                    padding: EdgeInsets.zero,
                    constraints: const BoxConstraints(
                      minWidth: 44,
                      minHeight: 44,
                    ),
                    style: IconButton.styleFrom(
                      backgroundColor: Colors.transparent,
                      padding: EdgeInsets.zero,
                    ),
                    onPressed: () => setState(() => _showInputGuide = false),
                  )
                : PopupMenuButton<String>(
                    tooltip: context.l10n.addContent,
                    icon: const Icon(Icons.add, size: 20),
                    // 图标作为内嵌在输入框左侧的语境动作，采用次级文字色与透明背景，
                    // 彻底去除独立外挂按钮感，与整条输入框融为一体。
                    iconColor: AppTheme.textSecondary,
                    padding: EdgeInsets.zero,
                    constraints: const BoxConstraints(
                      minWidth: 44,
                      minHeight: 44,
                    ),
                    style: IconButton.styleFrom(
                      backgroundColor: Colors.transparent,
                      padding: EdgeInsets.zero,
                    ),
                    onSelected: (value) {
                      if (value == 'directory') {
                        _pickDirectoryForImport();
                      } else {
                        setState(() => _showInputGuide = true);
                      }
                    },
                    itemBuilder: (_) => [
                      PopupMenuItem(
                        value: 'directory',
                        child: ListTile(
                          contentPadding: EdgeInsets.zero,
                          leading: Icon(Icons.folder_open_outlined, size: 18),
                          title: Text(context.l10n.selectDirectory),
                        ),
                      ),
                      PopupMenuItem(
                        value: 'guide',
                        child: ListTile(
                          contentPadding: EdgeInsets.zero,
                          leading: Icon(Icons.help_outline, size: 18),
                          title: Text(context.l10n.viewInputFormat),
                        ),
                      ),
                    ],
                  ),
          ),
        ],
      ),
    );
  }
}
