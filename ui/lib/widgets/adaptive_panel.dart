//! 自适应模态架构：桌面宽屏居中卡片 Dialog，移动/窄屏标准底抽屉 BottomSheet。

import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../theme/app_theme.dart';
import '../l10n/localization.dart';

/// 移动端（Android / iOS，非 Web）判定；消息气泡长按菜单等仍在用。
bool get isMobilePanel => !kIsWeb && (Platform.isAndroid || Platform.isIOS);

/// 面板呈现统一自适应入口：
/// - 桌面宽屏（>= 840px）：居中卡片 Dialog（黄金阅读宽度 580，发丝微光描边，拒绝底部升起抽屉）；
/// - 移动端 / 窄屏（< 840px）：标准底部抽屉（BottomSheet，单手可达，带顶部拖动把手）。
Future<T?> showPanelSheet<T>(
  BuildContext context, {
  required WidgetBuilder sheet,
}) {
  final size = MediaQuery.sizeOf(context);
  final isDesktop =
      !kIsWeb && (Platform.isLinux || Platform.isMacOS || Platform.isWindows);
  final isWide = size.width >= 840;

  if (isDesktop && isWide) {
    return showDialog<T>(
      context: context,
      barrierColor: Colors.black.withValues(alpha: 0.45),
      builder: (context) => Dialog(
        backgroundColor: Colors.transparent,
        elevation: 0,
        insetPadding: const EdgeInsets.symmetric(horizontal: 24, vertical: 32),
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 580),
          child: Material(
            color: AppTheme.surface1,
            shape: RoundedRectangleBorder(
              borderRadius: BorderRadius.circular(14),
              side: BorderSide(
                color: AppTheme.surface3.withValues(alpha: 0.6),
                width: 0.5,
              ),
            ),
            clipBehavior: Clip.antiAlias,
            elevation: 12,
            child: sheet(context),
          ),
        ),
      ),
    );
  }

  return showModalBottomSheet<T>(
    context: context,
    isScrollControlled: true,
    backgroundColor: AppTheme.surface0,
    shape: const RoundedRectangleBorder(
      borderRadius: BorderRadius.vertical(top: Radius.circular(16)),
    ),
    builder: sheet,
  );
}

/// 通用自适应面板壳：
/// 移动端展示拖动把手；桌面端自动隐藏把手并优化内边距。
class AdaptivePanelSheet extends StatelessWidget {
  final String title;
  final WidgetBuilder builder;

  /// 内容区最大高度占屏幕比例；长表单（如创建主题编辑器）可调大。
  final double maxHeightFactor;

  const AdaptivePanelSheet({
    super.key,
    required this.title,
    required this.builder,
    this.maxHeightFactor = 0.7,
  });

  @override
  Widget build(BuildContext context) {
    final size = MediaQuery.sizeOf(context);
    final isDesktopDialog = !kIsWeb &&
        (Platform.isLinux || Platform.isMacOS || Platform.isWindows) &&
        size.width >= 840;

    return SafeArea(
      top: !isDesktopDialog,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (!isDesktopDialog) const _SheetHandle(),
          Padding(
            padding: EdgeInsets.fromLTRB(20, isDesktopDialog ? 16 : 0, 8, 8),
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    title,
                    style: TextStyle(
                      fontSize: 16,
                      fontWeight: FontWeight.w600,
                      color: AppTheme.textPrimary,
                    ),
                  ),
                ),
                IconButton(
                  tooltip: context.l10n.close,
                  icon: const Icon(Icons.close, size: 20),
                  color: AppTheme.textSecondary,
                  onPressed: () => Navigator.of(context).pop(),
                ),
              ],
            ),
          ),
          if (isDesktopDialog) const Divider(height: 1),
          Flexible(
            child: ConstrainedBox(
              constraints: BoxConstraints(
                maxHeight: MediaQuery.sizeOf(context).height * maxHeightFactor,
              ),
              child: builder(context),
            ),
          ),
        ],
      ),
    );
  }
}

class _SheetHandle extends StatelessWidget {
  const _SheetHandle();

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.only(top: 10, bottom: 10),
      child: Container(
        width: 36,
        height: 4,
        decoration: BoxDecoration(
          color: AppTheme.surface3,
          borderRadius: BorderRadius.circular(2),
        ),
      ),
    );
  }
}
