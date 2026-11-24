import 'package:flex_color_scheme/flex_color_scheme.dart';
import 'package:material_ui/material_ui.dart';

import '../models/settings.dart' show AppFonts, AppThemePreset;
import 'design_tokens.dart';

/// 一整套界面色板（浅 / 深两套）。应用在 `AppTheme.apply()` 时切换，
/// 组件里继续写 `AppTheme.surface1` 就能自动跟随深浅模式。
class AppThemePalette {
  final Color surface0;
  final Color surface1;
  final Color surface2;
  final Color surface3;
  final Color surface4;
  final Color accentPrimary;
  final Color accentMuted;
  final Color textPrimary;
  final Color textSecondary;
  final Color textTertiary;
  final Color success;
  final Color warning;
  final Color error;

  /// 区域边界：功能区与其它区域/留白之间的接缝线。比 surface3 实一档，
  /// 深色下也要能被感知——各处不再各自调 alpha。
  final Color boundary;

  const AppThemePalette({
    required this.surface0,
    required this.surface1,
    required this.surface2,
    required this.surface3,
    required this.surface4,
    required this.accentPrimary,
    required this.accentMuted,
    required this.textPrimary,
    required this.textSecondary,
    required this.textTertiary,
    required this.success,
    required this.warning,
    required this.error,
    required this.boundary,
  });

  /// 深色：深墨表面 + 靓蓝强调（与品牌资产 assets/brand 的 #6A6FE0 轨道
  /// 同源）；暖橙退为语义色，仅在「进行中/提醒」类场景出现（warning 等）。
  static const dark = AppThemePalette(
    surface0: Color(0xFF05070C),
    surface1: Color(0xFF0A0D12),
    surface2: Color(0xFF0F131C),
    surface3: Color(0xFF161D2B),
    surface4: Color(0xFF1E2636),
    accentPrimary: Color(0xFF6A6FE0),
    accentMuted: Color(0xFF3D4186),
    textPrimary: Color(0xFFE8E9EC),
    textSecondary: Color(0xFF9BA1AB),
    textTertiary: Color(0xFF5F6570),
    success: Color(0xFF6EE7B7),
    warning: Color(0xFFFBBF24),
    error: Color(0xFFEF4444),
    boundary: Color(0xFF2A3450),
  );

  /// 浅色：暖白纸面 + 靓蓝强调（同品牌源色加深以保证对比度；accent 由
  /// 所选 flex 色卡动态给到，见 AppTheme.apply）
  static const light = AppThemePalette(
    surface0: Color(0xFFF4F5F7),
    surface1: Color(0xFFFFFFFF),
    surface2: Color(0xFFEFF1F4),
    surface3: Color(0xFFE1E4EA),
    surface4: Color(0xFFD3D8E0),
    accentPrimary: Color(0xFF4F53C4),
    accentMuted: Color(0xFF8A8FF5),
    textPrimary: Color(0xFF1A1D21),
    textSecondary: Color(0xFF5A6068),
    textTertiary: Color(0xFF8A919B),
    success: Color(0xFF047857),
    warning: Color(0xFFB45309),
    error: Color(0xFFDC2626),
    boundary: Color(0xFFCDD3DD),
  );
}

class AppTheme {
  // 当前生效的色板 + 强调色（跟着 flex_color_scheme 的预设走）
  static AppThemePalette _current = AppThemePalette.dark;
  static Color _accent = AppThemePalette.dark.accentPrimary;
  static Brightness _brightness = Brightness.dark;

  /// 切换全局色板。`accent` 传所选 flex 色卡的 primary，
  /// 让自定义组件（头像描边、激活态、spinner 等）跟着主题 preset 换色。
  static void apply(Brightness brightness, {Color? accent}) {
    _brightness = brightness;
    _current = brightness == Brightness.dark
        ? AppThemePalette.dark
        : AppThemePalette.light;
    if (accent != null) _accent = accent;
  }

  static Brightness get brightness => _brightness;

  static Color get surface0 => _current.surface0;
  static Color get surface1 => _current.surface1;
  static Color get surface2 => _current.surface2;
  static Color get surface3 => _current.surface3;
  static Color get surface4 => _current.surface4;

  /// 区域边界：功能区与其它区域/留白之间的接缝线（统一取色，不再各自调 alpha）。
  static Color get boundaryColor => _current.boundary;

  static Color get accentPrimary => _accent;
  static Color get accentMuted => _current.accentMuted;

  static Color get textPrimary => _current.textPrimary;
  static Color get textSecondary => _current.textSecondary;
  static Color get textTertiary => _current.textTertiary;

  static Color get success => _current.success;
  static Color get warning => _current.warning;
  static Color get error => _current.error;

  /// 7 类核心知识语义色相（低饱和沉静墨水色谱，用于徽标、侧栏分组与卡片标签）。
  /// 统一色相层级，消除各处手写 Tokyo Night 色板的失控现象。
  static Color knowledgeColor(String kind) {
    final dark = _brightness == Brightness.dark;
    return switch (kind) {
      'profile' || 'person' || 'relationship' =>
        dark ? const Color(0xFF818CF8) : const Color(0xFF4F46E5), // 人物/网络: 典雅靛蓝
      'recurring_cost' || 'asset' =>
        dark ? const Color(0xFFFBBF24) : const Color(0xFFD97706), // 成本/资产: 暖琥珀
      'capability' || 'method' || 'habit' =>
        dark ? const Color(0xFF34D399) : const Color(0xFF059669), // 能力/方法/习惯: 翡翠绿
      'project' || 'goal' || 'principle' =>
        dark ? const Color(0xFFA78BFA) : const Color(0xFF7C3AED), // 项目/目标/规律: 薰衣草紫
      'decision' || 'case' =>
        dark ? const Color(0xFF38BDF8) : const Color(0xFF0284C7), // 决策/案例: 晴空青
      'insight' || 'series' =>
        dark ? const Color(0xFFF472B6) : const Color(0xFFDB2777), // 洞察: 玫瑰灰
      'constraint' || 'topic' || 'source' =>
        dark ? const Color(0xFF94A3B8) : const Color(0xFF64748B), // 主题/素材: 暖石板灰
      _ => _current.accentMuted,
    };
  }

  // Spacing tokens
  static const space1 = 4.0;
  static const space2 = 8.0;
  static const space3 = 12.0;
  static const space4 = 16.0;
  static const space6 = 24.0;
  static const space8 = 32.0;
  static const space12 = 48.0;

  // Border radius tokens
  static const radiusSmall = 6.0;
  static const radiusMedium = 12.0;
  static const radiusLarge = 16.0;
  static const radiusFull = 999.0;

  /// flex_color_scheme 对应每套预设的色卡
  static FlexScheme flexSchemeOf(AppThemePreset preset) {
    return switch (preset) {
      AppThemePreset.amber => FlexScheme.amber,
      AppThemePreset.indigo => FlexScheme.indigo,
      AppThemePreset.aqua => FlexScheme.aquaBlue,
      AppThemePreset.violet => FlexScheme.deepPurple,
    };
  }

  /// 用 flex_color_scheme 搭 Material 主题（浅 / 深都由设定色卡派生）。
  /// 界面文案字体固定（[AppFonts.uiFont] + 中文回退链），不随用户设置变化；
  /// 用户内容的字体由 [ContentFont] 作用域单独注入（见 content_font.dart）。
  static ThemeData buildTheme(AppThemePreset preset, Brightness brightness) {
    final scheme = flexSchemeOf(preset);
    // 色板由 brightness 参数自包含派生，不读全局 _current——
    // 否则 buildTheme 与 AppTheme.apply() 在 build 同帧先后执行时，
    // 生成的主题会慢一拍用上一轮的色板（浅色启动首帧输入框变黑底）。
    final palette = brightness == Brightness.dark
        ? AppThemePalette.dark
        : AppThemePalette.light;
    final flex = brightness == Brightness.dark
        ? FlexThemeData.dark(
            scheme: scheme,
            useMaterial3: true,
            surfaceMode: FlexSurfaceMode.highScaffoldLowSurface,
            blendLevel: 22,
          )
        : FlexThemeData.light(
            scheme: scheme,
            useMaterial3: true,
            surfaceMode: FlexSurfaceMode.highScaffoldLowSurface,
            blendLevel: 12,
          );

    // 字体 + 行高微调（沿用现有 typography 习惯）
    final textTheme = _uiTextTheme(flex.textTheme);
    return flex.copyWith(
      scaffoldBackgroundColor: palette.surface0,
      colorScheme: flex.colorScheme.copyWith(
        surface: palette.surface1,
        surfaceContainer: palette.surface2,
        surfaceContainerHighest: palette.surface3,
        outline: palette.surface3,
        outlineVariant: palette.surface3.withValues(alpha: 0.7),
      ),
      dividerTheme: DividerThemeData(
        color: palette.surface3.withValues(alpha: 0.72),
        thickness: 1,
        space: 1,
      ),
      splashFactory: InkSparkle.splashFactory,
      textTheme: textTheme.copyWith(
        bodyLarge: textTheme.bodyLarge?.copyWith(height: 1.75, fontSize: 16),
        bodyMedium: textTheme.bodyMedium?.copyWith(height: 1.65, fontSize: 14),
        bodySmall: textTheme.bodySmall?.copyWith(height: 1.55, fontSize: 12),
      ),
      cardTheme: CardThemeData(
        color: palette.surface2,
        elevation: 0,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(radiusMedium),
        ),
      ),
      // 对话框圆角与卡片/输入框一致（M3 默认 28 过大）
      dialogTheme: DialogThemeData(
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(radiusMedium),
        ),
      ),
      inputDecorationTheme: InputDecorationTheme(
        filled: true,
        fillColor: palette.surface2,
        isDense: true,
        contentPadding: const EdgeInsets.symmetric(horizontal: 14, vertical: 11),
        hintStyle: TextStyle(color: palette.textTertiary, fontSize: 14),
        labelStyle: TextStyle(color: palette.textSecondary, fontSize: 12),
        border: OutlineInputBorder(
          borderRadius: BorderRadius.circular(radiusMedium),
          borderSide: BorderSide(
            color: palette.surface3.withValues(alpha: 0.6),
            width: 0.5,
          ),
        ),
        enabledBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(radiusMedium),
          borderSide: BorderSide(
            color: palette.surface3.withValues(alpha: 0.6),
            width: 0.5,
          ),
        ),
        focusedBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(radiusMedium),
          borderSide: BorderSide(
            color: palette.accentPrimary,
            width: 1.5,
          ),
        ),
        errorBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(radiusMedium),
          borderSide: BorderSide(
            color: palette.error,
            width: 1,
          ),
        ),
        focusedErrorBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(radiusMedium),
          borderSide: BorderSide(
            color: palette.error,
            width: 1.5,
          ),
        ),
      ),
      // 滚动条：桌面常驻细轨（4px，hover 加粗由 Scrollbar 自身处理），
      // 移动端自动隐去（thumbVisibility 由平台缺省决定，移动端捏合不出现）。
      scrollbarTheme: ScrollbarThemeData(
        thickness: WidgetStateProperty.resolveWith(
          (states) => states.contains(WidgetState.hovered) ? 7.0 : 4.0,
        ),
        radius: const Radius.circular(4),
        thumbColor: WidgetStateProperty.resolveWith(
          (states) => states.contains(WidgetState.hovered)
              ? palette.textTertiary.withValues(alpha: 0.75)
              : palette.textTertiary.withValues(alpha: 0.4),
        ),
        trackVisibility: WidgetStateProperty.all(false),
        interactive: true,
      ),
      // 抽屉 / 弹出菜单：与卡片同级的圆角与 surface 层级。
      drawerTheme: DrawerThemeData(
        backgroundColor: palette.surface1,
        shape: const RoundedRectangleBorder(),
      ),
      navigationDrawerTheme: NavigationDrawerThemeData(
        backgroundColor: palette.surface1,
        indicatorColor: palette.accentPrimary.withValues(alpha: 0.14),
        indicatorShape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(8),
        ),
        labelTextStyle: WidgetStateProperty.resolveWith(
          (states) => TextStyle(
            fontSize: TypographyTokens.body,
            fontWeight: states.contains(WidgetState.selected)
                ? FontWeight.w600
                : FontWeight.w500,
            color: states.contains(WidgetState.selected)
                ? palette.accentPrimary
                : palette.textSecondary,
          ),
        ),
        iconTheme: WidgetStateProperty.resolveWith(
          (states) => IconThemeData(
            size: 20,
            color: states.contains(WidgetState.selected)
                ? palette.accentPrimary
                : palette.textSecondary,
          ),
        ),
      ),
      popupMenuTheme: PopupMenuThemeData(
        color: palette.surface2,
        elevation: 6,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(radiusMedium),
          side: BorderSide(color: palette.surface3.withValues(alpha: 0.8)),
        ),
      ),
      snackBarTheme: SnackBarThemeData(
        // Fallback for framework snack bars. Operation feedback is positioned
        // by FeedbackToast in the root overlay; margins cannot move a
        // Scaffold snack bar to the top.
        behavior: SnackBarBehavior.floating,
        backgroundColor: palette.surface2.withValues(alpha: 0.98),
        contentTextStyle: TextStyle(
          color: palette.textPrimary,
          fontSize: 14,
          fontWeight: FontWeight.w500,
        ),
        elevation: 8,
        insetPadding: const EdgeInsets.all(16),
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(radiusMedium),
          side: BorderSide(
            color: palette.accentPrimary.withValues(alpha: 0.45),
          ),
        ),
      ),
      // 触控目标底线（Apple HIG 44pt）：按钮最小高度统一 44。桌面仍显紧凑
      //（内边距未变），但任何密度覆盖都不会把按钮压到触控不可用之下。
      elevatedButtonTheme: ElevatedButtonThemeData(
        style: ElevatedButton.styleFrom(
          minimumSize: const Size(64, DesignTokens.minTouchTarget),
        ),
      ),
      filledButtonTheme: FilledButtonThemeData(
        style: FilledButton.styleFrom(
          minimumSize: const Size(64, DesignTokens.minTouchTarget),
        ),
      ),
      outlinedButtonTheme: OutlinedButtonThemeData(
        style: OutlinedButton.styleFrom(
          minimumSize: const Size(64, DesignTokens.minTouchTarget),
        ),
      ),
      textButtonTheme: TextButtonThemeData(
        style: TextButton.styleFrom(
          minimumSize: const Size(48, DesignTokens.minTouchTarget),
        ),
      ),
      // 设计令牌注入：玻璃参数 / 平台差异通过 ThemeExtension 下发，
      // 组件里 AppDesignTheme.of(context) 读取，杜绝散落硬编码。
      // 运行时（main.dart）会按实际平台覆盖 isMobile；这里是静态兜底。
      extensions: [
        AppDesignTheme.resolve(brightness: brightness, isMobile: false),
      ],
    );
  }

  /// 兼容引用（等价于默认预设的深色主题）
  static ThemeData get darkTheme =>
      buildTheme(AppThemePreset.indigo, Brightness.dark);

  /// 表单文本框的统一样式（应用内的「唯一一把尺子」）。
  ///
  /// 出处是「创建主题 → 保存到知识库」弹窗的标题/标签字段：填充 surface2、
  /// 12 圆角、常态 1px surface3 描边、聚焦换主题强调色 1.5px 描边，
  /// isDense + 10/12 内边距（比全局 inputDecorationTheme 的 16 更紧凑）。
  /// 新增表单字段请走这里，不要再逐个手写 InputDecoration——手写很容易漂成
  /// OutlineInputBorder() 的粗黑框或全局默认的浮动 label，同一屏幕里两种样子。
  ///
  /// 需要常驻语义时用 [labelText]（浮动标签）；字段始终有值时用 [hintText]
  /// + [prefixIcon]（图标给语境），与参考弹窗的单行式一致。
  static InputDecoration fieldDecoration({
    String? hintText,
    String? labelText,
    Widget? prefixIcon,
    Widget? suffixIcon,
  }) {
    final border = OutlineInputBorder(
      borderRadius: BorderRadius.circular(radiusMedium),
      borderSide: BorderSide(
        color: surface3.withValues(alpha: 0.6),
        width: 0.5,
      ),
    );
    return InputDecoration(
      hintText: hintText,
      hintStyle: TextStyle(fontSize: 14, color: textTertiary),
      labelText: labelText,
      labelStyle: TextStyle(fontSize: 12, color: textSecondary),
      prefixIcon: prefixIcon,
      suffixIcon: suffixIcon,
      prefixIconConstraints: prefixIcon == null
          ? null
          : const BoxConstraints(minWidth: 36, minHeight: 36),
      isDense: true,
      contentPadding: const EdgeInsets.symmetric(horizontal: 14, vertical: 11),
      filled: true,
      fillColor: surface2,
      border: border,
      enabledBorder: border,
      focusedBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(radiusMedium),
        borderSide: BorderSide(color: accentPrimary, width: 1.5),
      ),
      errorBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(radiusMedium),
        borderSide: BorderSide(color: error, width: 1),
      ),
      focusedErrorBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(radiusMedium),
        borderSide: BorderSide(color: error, width: 1.5),
      ),
    );
  }

  /// 与 [fieldDecoration] 配套的输入文字样式（13.5 / 主文字色）。
  /// TextField 默认取 bodyLarge（16sp），比参考字段大一圈。
  static TextStyle get fieldTextStyle =>
      TextStyle(fontSize: 14, color: textPrimary);

  /// 界面固定字体：[AppFonts.uiFont] 打头；回退链 = 平台西文回退（Linux 的
  /// Ubuntu/Cantarell 等）+ [AppFonts.cjkFallback]。显式列出中文字体，避免
  /// 各平台引擎自选回退（如 Windows 上汉字落到日文字形）。
  static TextTheme _uiTextTheme(TextTheme base) {
    return base.apply(
      fontFamily: AppFonts.uiFont,
      fontFamilyFallback: [
        ...?base.bodyMedium?.fontFamilyFallback,
        ...AppFonts.cjkFallback,
      ],
    );
  }
}
