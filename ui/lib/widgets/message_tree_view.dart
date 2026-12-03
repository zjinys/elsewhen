import '../l10n/localization.dart';

import 'package:material_ui/material_ui.dart';

import '../models/conversation.dart';
import '../theme/app_theme.dart';
import '../theme/design_tokens.dart';

/// A tree node representing a message and its children
class MessageTreeNode {
  final Message message;
  final List<MessageTreeNode> children;
  int depth;

  MessageTreeNode({
    required this.message,
    List<MessageTreeNode>? children,
    this.depth = 0,
  }) : children = children ?? [];
}

/// Widget to display messages in a tree structure showing parent-child relationships
class MessageTreeView extends StatelessWidget {
  final List<Message> messages;
  final String? selectedMessageId;
  final Function(Message)? onMessageTap;
  final Function(Message)? onBranchTap;

  const MessageTreeView({
    super.key,
    required this.messages,
    this.selectedMessageId,
    this.onMessageTap,
    this.onBranchTap,
  });

  @override
  Widget build(BuildContext context) {
    final tree = _buildMessageTree(messages);

    return ListView.builder(
      padding: const EdgeInsets.all(16),
      itemCount: tree.length,
      itemBuilder: (context, index) {
        return _MessageTreeNodeWidget(
          node: tree[index],
          selectedMessageId: selectedMessageId,
          onMessageTap: onMessageTap,
          onBranchTap: onBranchTap,
        );
      },
    );
  }

  /// Build a tree structure from flat message list
  List<MessageTreeNode> _buildMessageTree(List<Message> messages) {
    final Map<String, MessageTreeNode> nodeMap = {};
    final List<MessageTreeNode> roots = [];

    // First pass: create all nodes
    for (final message in messages) {
      nodeMap[message.id] = MessageTreeNode(message: message);
    }

    // Second pass: link parents and children
    for (final message in messages) {
      final node = nodeMap[message.id]!;

      if (message.parentMessageId == null) {
        // Root message
        roots.add(node);
      } else {
        // Child message - add to parent's children
        final parent = nodeMap[message.parentMessageId];
        if (parent != null) {
          parent.children.add(node);
        } else {
          // Parent not found, treat as root
          roots.add(node);
        }
      }
    }

    // Calculate depths
    _calculateDepths(roots, 0);

    return roots;
  }

  void _calculateDepths(List<MessageTreeNode> nodes, int depth) {
    for (final node in nodes) {
      node.depth = depth;
      _calculateDepths(node.children, depth + 1);
    }
  }
}

class _MessageTreeNodeWidget extends StatelessWidget {
  final MessageTreeNode node;
  final String? selectedMessageId;
  final Function(Message)? onMessageTap;
  final Function(Message)? onBranchTap;

  const _MessageTreeNodeWidget({
    required this.node,
    this.selectedMessageId,
    this.onMessageTap,
    this.onBranchTap,
  });

  @override
  Widget build(BuildContext context) {
    final isSelected = node.message.id == selectedMessageId;
    final hasBranches = node.children.length > 1;
    final dark = AppTheme.brightness == Brightness.dark;
    final userAccent = AppTheme.accentInk;
    final assistantAccent = AppTheme.success;
    final branchColor = AppTheme.warning;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        // The message itself
        Padding(
          padding: EdgeInsets.only(left: node.depth * 32.0),
          child: GestureDetector(
            onTap: () => onMessageTap?.call(node.message),
            child: Container(
              margin: const EdgeInsets.only(bottom: 8),
              padding: const EdgeInsets.all(12),
              decoration: BoxDecoration(
                color: isSelected
                    ? AppTheme.accentPrimary.withValues(
                        alpha: dark ? 0.20 : 0.10,
                      )
                    : AppTheme.surface1,
                borderRadius: BorderRadius.circular(12),
                border: Border.all(
                  color: isSelected
                      ? AppTheme.accentPrimary
                      : AppTheme.boundaryColor.withValues(
                          alpha: dark ? 0.45 : 0.8,
                        ),
                  width: isSelected ? 2 : 1,
                ),
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      // Role indicator
                      Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 8,
                          vertical: 4,
                        ),
                        decoration: BoxDecoration(
                          color: node.message.isUser
                              ? AppTheme.accentPrimary.withValues(
                                  alpha: dark ? 0.20 : 0.12,
                                )
                              : assistantAccent.withValues(
                                  alpha: dark ? 0.20 : 0.12,
                                ),
                          borderRadius: BorderRadius.circular(4),
                        ),
                        child: Text(
                          node.message.isUser ? 'User' : 'Assistant',
                          style: TextStyle(
                            fontSize: 11,
                            fontWeight: FontWeight.w600,
                            color: node.message.isUser
                                ? userAccent
                                : assistantAccent,
                          ),
                        ),
                      ),
                      if (hasBranches) ...[
                        const SizedBox(width: 8),
                        // Branch indicator
                        GestureDetector(
                          onTap: () => onBranchTap?.call(node.message),
                          child: Container(
                            padding: const EdgeInsets.symmetric(
                              horizontal: 6,
                              vertical: 2,
                            ),
                            decoration: BoxDecoration(
                              color: branchColor.withValues(alpha: 0.15),
                              borderRadius: BorderRadius.circular(4),
                              border: Border.all(
                                color: branchColor.withValues(alpha: 0.35),
                              ),
                            ),
                            child: Row(
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                Icon(
                                  Icons.call_split,
                                  size: DesignTokens.iconMicro,
                                  color: branchColor,
                                ),
                                const SizedBox(width: 4),
                                Text(
                                  context.l10n.l6BranchesArg079379(
                                    (node.children.length).toString(),
                                  ),
                                  style: TextStyle(
                                    fontSize: 11,
                                    fontWeight: FontWeight.w500,
                                    color: branchColor,
                                  ),
                                ),
                              ],
                            ),
                          ),
                        ),
                      ],
                      const Spacer(),
                      // Timestamp
                      Text(
                        _formatTime(context, node.message.createdAt),
                        style: TextStyle(
                          fontSize: 11,
                          color: AppTheme.textTertiary,
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 8),
                  // Message content
                  Text(
                    node.message.content,
                    style: TextStyle(
                      fontSize: 14,
                      color: AppTheme.textPrimary,
                      height: 1.5,
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
        // Child messages
        ...node.children.map(
          (child) => _MessageTreeNodeWidget(
            node: child,
            selectedMessageId: selectedMessageId,
            onMessageTap: onMessageTap,
            onBranchTap: onBranchTap,
          ),
        ),
      ],
    );
  }

  String _formatTime(BuildContext context, DateTime time) {
    final now = DateTime.now();
    final diff = now.difference(time);

    if (diff.inMinutes < 1) {
      return context.l10n.justNow;
    } else if (diff.inMinutes < 60) {
      return context.l10n.l6Arg0MinutesAgo6b0c6((diff.inMinutes).toString());
    } else if (diff.inHours < 24) {
      return context.l10n.l6Arg0HoursAgoaf702((diff.inHours).toString());
    } else if (diff.inDays < 7) {
      return context.l10n.l6Arg0DaysAgo70636((diff.inDays).toString());
    } else {
      return '${time.month}/${time.day}';
    }
  }
}
