part of '../wiki_ai_chat_panel.dart';

//! 对话气泡组件（公共 WikiChatBubble/AiMessageBody）
/// 聊天气泡：页面 AI 对话与导入预览共用
class WikiChatBubble extends ConsumerWidget {
  final ContentChatMessage message;
  final bool pending;
  final VoidCallback? onExpand;
  final ValueChanged<String>? onUseSelection;

  /// 可选消息元信息与操作栏，由调用方提供；有此栏时复制入口也由该栏承载。
  final Widget? header;

  const WikiChatBubble({
    super.key,
    required this.message,
    this.onExpand,
    this.onUseSelection,
    this.header,
  }) : pending = false;

  const WikiChatBubble.pending({super.key})
    : message = const ContentChatMessage(role: 'assistant', content: ''),
      pending = true,
      onExpand = null,
      header = null,
      onUseSelection = null;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    // 副面板气泡跟随对话流字号阶梯（panel 档，原固定 13），
    // 主对话调字号时这里同步缩放。
    final fontSize = ref.watch(
      settingsProvider.select((s) => chatTypeScaleOf(s).panel),
    );
    final isUser = message.role == 'user';
    final bubbleStyle = ChatBubbleStyle.of(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: AppTheme.space3),
      child: Row(
        mainAxisAlignment: isUser
            ? MainAxisAlignment.end
            : MainAxisAlignment.start,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (!isUser) ...[
            _buildAvatar(bubbleStyle),
            const SizedBox(width: 8),
          ] else
            const SizedBox(width: 48),
          Flexible(
            child: Column(
              crossAxisAlignment: isUser
                  ? CrossAxisAlignment.end
                  : CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                if (header != null)
                  Padding(
                    padding: const EdgeInsets.only(bottom: AppTheme.space1),
                    child: header!,
                  ),
                GestureDetector(
                  onDoubleTap: onExpand,
                  child: Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 12,
                      vertical: 8,
                    ),
                    decoration: isUser
                        ? bubbleStyle.userBubble()
                        : bubbleStyle.assistantCard(
                            darkFill: AppTheme.surface2,
                          ),
                    child: pending
                        ? Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              SizedBox(
                                width: 12,
                                height: 12,
                                child: CircularProgressIndicator(
                                  strokeWidth: 2,
                                ),
                              ),
                              SizedBox(width: 8),
                              Text(
                                context.l10n.thinkingShort,
                                style: TextStyle(
                                  fontSize: 12,
                                  color: bubbleStyle.palette.textSecondary,
                                ),
                              ),
                            ],
                          )
                        : isUser
                        ? ContentFontScope(
                            child: SelectableText(
                              message.content,
                              contextMenuBuilder: (context, state) =>
                                  AdaptiveTextSelectionToolbar.buttonItems(
                                    anchors: state.contextMenuAnchors,
                                    buttonItems: [
                                      ...state.contextMenuButtonItems,
                                      if (onUseSelection != null &&
                                          !state
                                              .textEditingValue
                                              .selection
                                              .isCollapsed)
                                        ContextMenuButtonItem(
                                          label: context.l10n.goalUseSelection,
                                          onPressed: () {
                                            final value =
                                                state.textEditingValue;
                                            final text = value.selection
                                                .textInside(value.text);
                                            ContextMenuController.removeAny();
                                            onUseSelection!(text);
                                          },
                                        ),
                                    ],
                                  ),
                              style: TextStyle(
                                fontSize: fontSize,
                                height: 1.55,
                                color: bubbleStyle.palette.textPrimary,
                              ),
                            ),
                          )
                        : _AiMessageBody(
                            content: message.content,
                            onUseSelection: onUseSelection,
                            showCopyButton: header == null,
                          ),
                  ),
                ),
              ],
            ),
          ),
          if (isUser) const SizedBox(width: 8),
        ],
      ),
    );
  }

  Widget _buildAvatar(ChatBubbleStyle bubbleStyle) {
    return Container(
      width: 26,
      height: 26,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: bubbleStyle.accent.withValues(alpha: 0.18),
        shape: BoxShape.circle,
      ),
      child: Text(
        'EW',
        style: TextStyle(
          fontSize: 11,
          fontWeight: FontWeight.w700,
          color: bubbleStyle.accentInk,
        ),
      ),
    );
  }
}

/// AI 消息正文：Markdown 渲染；没有消息操作栏时在正文末尾提供复制。
/// 复制整条原始 markdown（与主对话「复制这条消息」一致），点击后给轻量反馈。
class _AiMessageBody extends ConsumerStatefulWidget {
  final String content;

  final ValueChanged<String>? onUseSelection;
  final bool showCopyButton;

  const _AiMessageBody({
    required this.content,
    this.onUseSelection,
    this.showCopyButton = true,
  });

  @override
  ConsumerState<_AiMessageBody> createState() => _AiMessageBodyState();
}

class _AiMessageBodyState extends ConsumerState<_AiMessageBody> {
  String _selection = '';
  String get content => widget.content;
  ValueChanged<String>? get onUseSelection => widget.onUseSelection;

  @override
  Widget build(BuildContext context) {
    final fontSize = ref.watch(
      settingsProvider.select((s) => chatTypeScaleOf(s).panel),
    );
    final bubbleStyle = ChatBubbleStyle.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.end,
      mainAxisSize: MainAxisSize.min,
      children: [
        Align(
          alignment: Alignment.centerLeft,
          // 桌面端包 SelectionArea：配合 MarkdownView 块的选择注册，
          // 拖选 AI 输出后 Ctrl+C 即可复制（与主对话一致）；
          // 移动端不用（避免长按选字与菜单手势竞争）。
          child: isMobilePanel && onUseSelection == null
              ? MarkdownView(
                  markdown: content,
                  baseStyle: TextStyle(
                    fontSize: fontSize,
                    height: 1.55,
                    color: bubbleStyle.palette.textPrimary,
                  ),
                )
              : SelectionArea(
                  onSelectionChanged: (value) =>
                      _selection = value?.plainText ?? '',
                  contextMenuBuilder: (context, state) =>
                      AdaptiveTextSelectionToolbar.buttonItems(
                        anchors: state.contextMenuAnchors,
                        buttonItems: [
                          ...state.contextMenuButtonItems,
                          if (onUseSelection != null &&
                              _selection.trim().isNotEmpty)
                            ContextMenuButtonItem(
                              label: context.l10n.goalUseSelection,
                              onPressed: () {
                                final text = _selection;
                                ContextMenuController.removeAny();
                                onUseSelection!(text);
                              },
                            ),
                        ],
                      ),
                  child: MarkdownView(
                    markdown: content,
                    baseStyle: TextStyle(
                      fontSize: fontSize,
                      height: 1.55,
                      color: bubbleStyle.palette.textPrimary,
                    ),
                  ),
                ),
        ),
        // 复制入口放正文右下角，轻量不占行高。
        if (widget.showCopyButton)
          IconButton(
            tooltip: context.l10n.copyThisMessage,
            icon: Icon(
              Icons.copy_rounded,
              size: DesignTokens.iconMicro,
              color: bubbleStyle.metadataColor,
            ),
            visualDensity: VisualDensity.compact,
            padding: EdgeInsets.zero,
            constraints: const BoxConstraints(minWidth: 22, minHeight: 18),
            onPressed: () async {
              await Clipboard.setData(ClipboardData(text: content));
              if (!context.mounted) return;
              FeedbackToast.of(context).show(
                SnackBar(
                  content: Text(context.l10n.copiedMessage),
                  duration: const Duration(seconds: 1),
                  behavior: SnackBarBehavior.floating,
                  shape: const RoundedRectangleBorder(
                    borderRadius: BorderRadius.all(Radius.circular(999)),
                  ),
                ),
              );
            },
          ),
      ],
    );
  }
}
