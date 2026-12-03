import 'package:material_ui/material_ui.dart';

import 'app_theme.dart';

/// 设计令牌层：把「视觉决策」从组件里抽出来，集中在一个文件中管理。
///
/// 层级：
///   DesignTokens        —— 不变的原始常量（模糊值、阴影、时长、曲线、断点）
///   MotionTokens        —— 时长 / 曲线（配合 MediaQuery.disableAnimations 降级）
///   ShadowTokens        —— 多层柔和阴影（随深浅模式切换）
///   Breakpoints         —— 响应式断点 + 当前设备的 FormFactor 判定
///   AppDesignTheme      —— ThemeExtension：把随平台/亮度变化的玻璃参数
///                          注入 ThemeData，组件通过 AppDesignTheme.of(context)
///                          读取；无 Theme 环境（单测）可用 .lerp 回退。
class DesignTokens {
  DesignTokens._();

  // ── 背景模糊（BackdropFilter sigma） ──
  /// 桌面端最大模糊：标题栏 / 悬浮面板。
  static const double blurDesktop = 20;

  /// 移动端略低：GPU 弱 + 省电，视觉差异几乎不可感。
  static const double blurMobile = 12;

  /// 低功耗 / 减少动效模式下直接归零（关闭模糊，保留半透明底）。
  static const double blurReduced = 0;

  // ── 弹窗 / 面板 ──
  static const double dialogMaxWidth = 560;
  static const double contentMaxWidth = 1280;

  // ── 触控与按压反馈 ──
  /// 按下时的微收缩比例（物理回弹感）。
  static const double pressScale = 0.98;

  // ── 边框与发丝线（高质感切边） ──
  /// 统一发丝细边框（0.5px，深色微白光，浅色微灰阴），消除生硬粗线。
  static Border hairlineBorder(bool dark) => Border.all(
    color: dark
        ? Colors.white.withValues(alpha: 0.08)
        : const Color(0xFF1E2638).withValues(alpha: 0.08),
    width: 0.5,
  );

  /// 统一发丝细分割线
  static BorderSide hairlineSide(bool dark) => BorderSide(
    color: dark
        ? Colors.white.withValues(alpha: 0.08)
        : const Color(0xFF1E2638).withValues(alpha: 0.08),
    width: 0.5,
  );

  /// 统一精工卡片装饰
  static BoxDecoration cardDecoration(
    bool dark, {
    Color? surface,
    double radius = 12,
    bool withBorder = true,
  }) => BoxDecoration(
    color: surface,
    borderRadius: BorderRadius.circular(radius),
    border: withBorder ? hairlineBorder(dark) : null,
    boxShadow: ShadowTokens.level1(dark),
  );

  // ── 触控目标（移动端 ≥44） ──
  static const double minTouchTarget = 44;

  // ── 图标尺寸（唯一一张表：只有两档） ──
  /// 界面内常规图标（按钮、列表项、行内强调）统一 18。
  /// 空态主图等超大图标另写在页面里（40/48），不在此表内。
  static const double icon = 18;

  /// 微图标：徽标、状态点、文字基线对齐的小图标统一 14。
  /// 除这两个值外不再出现别的手写图标尺寸。
  static const double iconMicro = 14;
}

/// 全局字阶规范（Typography Scale）：
///
/// 严格收敛至 5 个固定档位，杜绝 10, 10.5, 11.5, 12.5, 13.5 等碎屑半角字号：
/// - micro (11): 时间戳、徽标角标、辅助小标签、快捷键提示（取代 10 / 10.5）
/// - secondary (12): 状态栏按钮、次级说明、列表副标题、属性说明（取代 11.5 / 12.5）
/// - body (14): 列表主标题、待办/目标正文、输入框正文、标准卡片内容（取代 13.5）
/// - reading (15): AI 对话流沉浸阅读正文字号基准
/// - title (16): 卡片主标题、弹窗/面板主标题
class TypographyTokens {
  TypographyTokens._();

  /// 微注 / 标签 / 徽标 / 时间戳（统一 11px）
  static const double micro = 11;

  /// 次要文本 / 状态条按钮 / 属性说明 / 辅助信息（统一 12px）
  static const double secondary = 12;

  /// 列表项标题 / 待办·目标正文 / 输入框文字 / 常规卡片正文（统一 14px）
  static const double body = 14;

  /// 沉浸阅读基准（AI 消息正文字号，基准 15px）
  static const double reading = 15;

  /// 卡片标题 / 面板标题 / 弹窗标题（统一 16px）
  static const double title = 16;
}

/// 时长与曲线：交互动画 120–250ms，全部 easeOut 家族（不用 easeIn）。
class MotionTokens {
  MotionTokens._();

  static const Duration press = Duration(milliseconds: 120);
  static const Duration hover = Duration(milliseconds: 140);
  static const Duration fade = Duration(milliseconds: 200);
  static const Duration panel = Duration(milliseconds: 250);

  static const Curve standard = Curves.easeOutCubic;
  static const Curve emphasized = Curves.easeOutQuart;

  /// 尊重「减少动效」系统设置：返回缩短为 0 的时长。
  static Duration effective(BuildContext context, Duration d) =>
      MediaQuery.maybeDisableAnimationsOf(context) ?? false ? Duration.zero : d;
}

/// 阴影：多层低透明度叠加，深色模式用纯黑环境光、浅色模式带一点蓝灰。
class ShadowTokens {
  ShadowTokens._();

  static List<BoxShadow> level1(bool dark) => [
    BoxShadow(
      color: dark
          ? Colors.black.withValues(alpha: 0.28)
          : const Color(0xFF33415C).withValues(alpha: 0.06),
      blurRadius: 6,
      offset: const Offset(0, 2),
    ),
  ];

  static List<BoxShadow> level2(bool dark) => [
    BoxShadow(
      color: dark
          ? Colors.black.withValues(alpha: 0.35)
          : const Color(0xFF33415C).withValues(alpha: 0.08),
      blurRadius: 12,
      offset: const Offset(0, 4),
    ),
    BoxShadow(
      color: dark
          ? Colors.black.withValues(alpha: 0.18)
          : const Color(0xFF33415C).withValues(alpha: 0.04),
      blurRadius: 3,
      offset: const Offset(0, 1),
    ),
  ];

  /// 悬浮层（弹窗 / 下拉 / 补全面板）：明显脱离背景。
  static List<BoxShadow> overlay(bool dark) => [
    BoxShadow(
      color: dark
          ? Colors.black.withValues(alpha: 0.5)
          : const Color(0xFF1E293B).withValues(alpha: 0.15),
      blurRadius: 24,
      offset: const Offset(0, 10),
    ),
    BoxShadow(
      color: dark
          ? Colors.black.withValues(alpha: 0.25)
          : const Color(0xFF1E293B).withValues(alpha: 0.08),
      blurRadius: 6,
      offset: const Offset(0, 2),
    ),
  ];

  /// 模态层遮罩：深色保留 45% 压暗背景，浅色降到 24% 避免白底发脏。
  static Color barrierColor(bool dark) =>
      Colors.black.withValues(alpha: dark ? 0.45 : 0.24);

  /// 主色光晕（强调按钮 / 激活态）：克制使用。
  static List<BoxShadow> accentGlow(Color accent) => [
    BoxShadow(
      color: accent.withValues(alpha: 0.30),
      blurRadius: 16,
      spreadRadius: -2,
      offset: const Offset(0, 4),
    ),
  ];
}

/// 响应式断点。<600 手机；600–1024 平板/小窗；>1024 桌面。
/// 平台判定（isMobilePlatform）优先于断点——手机横屏不当桌面渲染。
enum FormFactor { phone, tablet, desktop }

class Breakpoints {
  Breakpoints._();

  static const double phone = 600;
  static const double desktop = 1024;

  static FormFactor of(BuildContext context, {bool isMobilePlatform = false}) {
    if (isMobilePlatform) return FormFactor.phone;
    final w = MediaQuery.sizeOf(context).width;
    if (w < phone) return FormFactor.phone;
    if (w < desktop) return FormFactor.tablet;
    return FormFactor.desktop;
  }
}

/// 玻璃参数（随亮度 + 平台变化的令牌集合），通过 ThemeExtension 注入。
@immutable
class AppDesignTheme extends ThemeExtension<AppDesignTheme> {
  /// 玻璃模糊 sigma（BackdropFilter 用；0 = 关闭模糊）。
  final double glassBlur;

  /// 玻璃面板填充透明度（叠在 surface1 之上）。
  final double glassFillOpacity;

  /// 玻璃边框透明度。
  final double glassBorderOpacity;

  /// 玻璃顶部 1px 高光线透明度。
  final double glassHighlightOpacity;

  /// 是否为深色模式（组件挑阴影/高光时用）。
  final bool isDark;

  /// 是否移动端平台（调模糊与触控目标时用）。
  final bool isMobile;

  const AppDesignTheme({
    required this.glassBlur,
    required this.glassFillOpacity,
    required this.glassBorderOpacity,
    required this.glassHighlightOpacity,
    required this.isDark,
    required this.isMobile,
  });

  /// 深色：底更透（0.55）让模糊透出来，边框用白光发丝线；浅色：填充
  /// 降到 0.62（0.72 实测几乎不透明、玻璃感全无），边框改用深色发丝线
  /// （浅色背景上白边框不可见），顶部高亮保持明亮。玻璃可读性靠填充，
  /// 通透感靠模糊透出的底层色块——两者靠这两个值平衡。
  factory AppDesignTheme.resolve({
    required Brightness brightness,
    required bool isMobile,
    bool reduceMotion = false,
    AppThemeVariant? variant,
  }) {
    final resolved = variant ?? AppThemeVariant.fromBrightness(brightness);
    final dark = resolved.isDark;
    final blur = reduceMotion
        ? DesignTokens.blurReduced
        : (isMobile ? DesignTokens.blurMobile : DesignTokens.blurDesktop);
    return AppDesignTheme(
      glassBlur: blur,
      glassFillOpacity: switch (resolved) {
        AppThemeVariant.light => 0.62,
        AppThemeVariant.softDark => 0.74,
        AppThemeVariant.dark => 0.55,
      },
      glassBorderOpacity: switch (resolved) {
        AppThemeVariant.light => 0.14,
        AppThemeVariant.softDark => 0.07,
        AppThemeVariant.dark => 0.10,
      },
      glassHighlightOpacity: switch (resolved) {
        AppThemeVariant.light => 0.80,
        AppThemeVariant.softDark => 0.05,
        AppThemeVariant.dark => 0.08,
      },
      isDark: dark,
      isMobile: isMobile,
    );
  }

  /// 组件读取入口；无 extension 时按亮度现场合成（健壮回退）。
  static AppDesignTheme of(BuildContext context, {bool isMobile = false}) {
    final ext = Theme.of(context).extension<AppDesignTheme>();
    if (ext != null) return ext;
    return AppDesignTheme.resolve(
      brightness: AppTheme.brightness,
      isMobile: isMobile,
      reduceMotion: MediaQuery.maybeDisableAnimationsOf(context) ?? false,
      variant: AppTheme.variant,
    );
  }

  @override
  AppDesignTheme copyWith({
    double? glassBlur,
    double? glassFillOpacity,
    double? glassBorderOpacity,
    double? glassHighlightOpacity,
    bool? isDark,
    bool? isMobile,
  }) {
    return AppDesignTheme(
      glassBlur: glassBlur ?? this.glassBlur,
      glassFillOpacity: glassFillOpacity ?? this.glassFillOpacity,
      glassBorderOpacity: glassBorderOpacity ?? this.glassBorderOpacity,
      glassHighlightOpacity:
          glassHighlightOpacity ?? this.glassHighlightOpacity,
      isDark: isDark ?? this.isDark,
      isMobile: isMobile ?? this.isMobile,
    );
  }

  @override
  AppDesignTheme lerp(ThemeExtension<AppDesignTheme>? other, double t) {
    if (other is! AppDesignTheme) return this;
    return AppDesignTheme(
      glassBlur: lerpDouble(glassBlur, other.glassBlur, t),
      glassFillOpacity: lerpDouble(glassFillOpacity, other.glassFillOpacity, t),
      glassBorderOpacity: lerpDouble(
        glassBorderOpacity,
        other.glassBorderOpacity,
        t,
      ),
      glassHighlightOpacity: lerpDouble(
        glassHighlightOpacity,
        other.glassHighlightOpacity,
        t,
      ),
      isDark: t < 0.5 ? isDark : other.isDark,
      isMobile: t < 0.5 ? isMobile : other.isMobile,
    );
  }

  double lerpDouble(double a, double b, double t) => a + (b - a) * t;
}
