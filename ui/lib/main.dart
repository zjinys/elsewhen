import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'theme/app_theme.dart';
import 'theme/design_tokens.dart';
import 'theme/content_font.dart';
import 'models/settings.dart';
import 'l10n/app_localizations.dart';
import 'l10n/app_locale.dart';
import 'screens/lock_screen.dart';
import 'screens/main_screen.dart';
import 'providers/app_provider.dart';
import 'providers/settings_provider.dart';
import 'utils/app_lock.dart';
import 'utils/editor_localization.dart';
import 'utils/error_report.dart';
import 'utils/system_fonts.dart';

/// 移动端 / 通用入口：不可达任何 nativeapi 引用（其 FFI 结构会让
/// Android release AOT 崩溃）。桌面端窗口 chrome（无边框/尺寸/置顶）
/// 在 main_desktop.dart 里初始化，桌面构建用 --target=lib/main_desktop.dart。
void main(List<String> args) async {
  WidgetsFlutterBinding.ensureInitialized();
  // AppFlowy editor 的占位符/斜杠菜单读静态 l10n，启动时先加载中文文案。
  await configureEditorLocalization();
  // 漏网异常（widget 构建失败、没 await 的 Future）也要进诊断日志，
  // 必须在 runApp 之前装。
  installGlobalErrorHandlers();

  // Android：系统状态栏保持显示（标题栏已按 SafeArea 避开）。
  // 图标配色跟随主题亮度：深色界面白图标、浅色界面深图标。
  // 这里只设一次初值；主题切换时由 ElsewhenApp.build 里的
  // AnnotatedRegion 再按当前 brightness 覆盖。
  if (!kIsWeb && Platform.isAndroid) {
    SystemChrome.setSystemUIOverlayStyle(
      const SystemUiOverlayStyle(statusBarIconBrightness: Brightness.light),
    );
  }

  runApp(
    // Riverpod 3 默认对失败 provider 指数退避自动重试；桥接/DB 失败多为
    // 确定性错误，重试只会刷日志，关闭以保持 v2 的失败即停行为。
    ProviderScope(
      retry: (retryCount, error) => null,
      child: const ElsewhenApp(),
    ),
  );
}

class ElsewhenApp extends ConsumerStatefulWidget {
  const ElsewhenApp({super.key});

  @override
  ConsumerState<ElsewhenApp> createState() => _ElsewhenAppState();
}

class _ElsewhenAppState extends ConsumerState<ElsewhenApp>
    with WidgetsBindingObserver {
  /// 打开密码：null=查询中（先展示启动页），true/false=是否已设置。
  /// 设置后启动先停锁屏，验证通过置 _appUnlocked 放行。
  bool? _appLockEnabled;
  bool _appUnlocked = false;
  final AppLockService _appLockService = AppLockService();

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  @override
  void didChangeLocales(List<Locale>? locales) {
    if (ref.read(appInitializationProvider).hasValue) {
      unawaited(
        ref
            .read(settingsProvider.notifier)
            .synchronizeLanguage()
            .catchError((Object e) => debugPrint('language update failed: $e')),
      );
    }
  }

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    // 查询是否设置了打开密码：与桥接初始化并行，失败按未设置放行，
    // 避免安全存储异常时把用户挡在门外。
    _appLockService
        .isEnabled()
        .then((enabled) {
          if (mounted) setState(() => _appLockEnabled = enabled);
        })
        .catchError((_) {
          if (mounted) setState(() => _appLockEnabled = false);
        });
    // Trigger initialization
    Future.microtask(() async {
      try {
        await ref.read(appInitializationProvider.future);
        // 桥接初始化完成后再加载持久化的主题偏好（app_meta 里的 theme_mode / theme_preset），
        // 避免与 RustLib.init() 竞态
        ref.read(settingsProvider.notifier).loadThemeFromBridge();
      } catch (e) {
        debugPrint('loadThemeFromBridge skipped: $e');
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    // Watch initialization status
    final initAsync = ref.watch(appInitializationProvider);
    final settings = ref.watch(settingsProvider);

    final platformBrightness = MediaQuery.platformBrightnessOf(context);
    final variant = switch (settings.themeMode) {
      AppThemeMode.light => AppThemeVariant.light,
      AppThemeMode.softDark => AppThemeVariant.softDark,
      AppThemeMode.dark => AppThemeVariant.dark,
      AppThemeMode.system => AppThemeVariant.fromBrightness(platformBrightness),
    };
    final brightness = variant.brightness;
    final darkVariant = variant.isDark ? variant : AppThemeVariant.dark;
    final lightTheme = AppTheme.buildTheme(
      settings.themePreset,
      Brightness.light,
      variant: AppThemeVariant.light,
    );
    final darkTheme = AppTheme.buildTheme(
      settings.themePreset,
      Brightness.dark,
      variant: darkVariant,
    );
    // 平台相关的玻璃令牌（移动端模糊更低、减少动效时关模糊）按运行时
    // 环境覆盖——buildTheme 里的是静态兜底，真实参数在这里注入。
    final isMobilePlatform = !kIsWeb && (Platform.isAndroid || Platform.isIOS);
    final lightTokens = AppDesignTheme.resolve(
      brightness: Brightness.light,
      isMobile: isMobilePlatform,
      variant: AppThemeVariant.light,
      // 系统「减少动效」偏好在第一帧 MediaQuery 未必就绪，这里先按平台给；
      // 组件内 AppDesignTheme.of / MotionTokens.effective 再按 MediaQuery 降级。
      reduceMotion: false,
    );
    final darkTokens = AppDesignTheme.resolve(
      brightness: Brightness.dark,
      isMobile: isMobilePlatform,
      variant: darkVariant,
      reduceMotion: false,
    );
    final lightThemed = lightTheme.copyWith(extensions: [lightTokens]);
    final darkThemed = darkTheme.copyWith(extensions: [darkTokens]);
    final activeTheme = variant.isDark ? darkThemed : lightThemed;
    // 把当前色卡（含 accent）与变体同步给自定义组件用的全局色板
    AppTheme.apply(
      brightness,
      accent: activeTheme.colorScheme.primary,
      variant: variant,
    );

    // 深浅 / 配色变化时整棵子树重建，保证用 AppTheme.* 硬编码的自定义配色全部刷新。
    // 内容字体不进 key：只有内容区依赖 [ContentFont]，切换时按需重建即可。
    final themeKey = ValueKey(
      '${settings.themeMode.name}-${settings.themePreset.name}',
    );

    // 每次 build 重新解析：本地字体索引就绪后（loadThemeFromBridge 末尾的
    // state 刷新）同一存值可能从回退值变为真实家族名。
    final contentFamily = resolveFontFamily(
      settings.fontName,
      fallback: AppFonts.defaultFont,
    );

    return AnnotatedRegion<SystemUiOverlayStyle>(
      // Android 状态栏背景与 App 首屏背景同色（surface0，已在上行
      // AppTheme.apply 按 brightness 更新），否则浅色模式下系统状态栏
      // 仍是 styles.xml 的原厂色，与界面断开。图标跟随亮度。
      // 只影响移动端（桌面端无系统状态栏概念），iOS 由系统自动处理。
      value: SystemUiOverlayStyle(
        statusBarColor: AppTheme.surface0,
        statusBarIconBrightness: brightness == Brightness.dark
            ? Brightness.light
            : Brightness.dark,
        statusBarBrightness: brightness == Brightness.dark
            ? Brightness.dark
            : Brightness.light,
        // 底部导航栏同背景：状态栏对齐了再露一条异色底栏同样难看。
        systemNavigationBarColor: AppTheme.surface0,
        systemNavigationBarIconBrightness: brightness == Brightness.dark
            ? Brightness.light
            : Brightness.dark,
      ),
      child: ContentFont(
        family: contentFamily,
        child: MaterialApp(
          title: 'Elsewhen',
          locale: resolveAppLocale(
            settings.language,
            WidgetsBinding.instance.platformDispatcher.locales,
          ),
          supportedLocales: AppLocalizations.supportedLocales,
          theme: lightThemed,
          darkTheme: darkThemed,
          themeMode: switch (settings.themeMode) {
            AppThemeMode.light => ThemeMode.light,
            AppThemeMode.softDark || AppThemeMode.dark => ThemeMode.dark,
            AppThemeMode.system => ThemeMode.system,
          },
          debugShowCheckedModeBanner: false,
          // 3.50 迁移注意：mui.MaterialApp 会自动注入 material_ui/cupertino_ui 的
          // Default*Localizations（en-only）。gen-l10n 生成文件里的 Global*Localizations
          // 来自框架 flutter_localizations 包，其 MaterialLocalizations/CupertinoLocalizations
          // 与 mui/cui 包是同名不同库的类（不同 Type），无法覆盖注入的 en-only 代理——
          // 混用会让 zh 环境报「not supported by all delegates」且 Material 文案静默回落英文。
          // 因此这里不使用生成文件的 localizationsDelegates，改用 mui 的 Global 代理组合。
          localizationsDelegates: [
            AppLocalizations.delegate,
            ...GlobalMaterialLocalizations.delegates,
            AppEditorLocalizationsDelegate(),
          ],
          // 桌面窗口不裁圆角（FlClash 纪律）：窗口不透明直角，圆角交给系统
          // （Win11 DWM 自动圆角、macOS 系统圆角、Linux 直角）。自裁圆角需要
          // 透明窗口背景，而透明像素在 Windows 上被 DWM 合成为白色留一圈白边。
          home: Builder(
            builder: (context) => initAsync.when(
              data: (initialized) {
                if (!initialized) {
                  return Scaffold(
                    body: Center(
                      child: Text(
                        AppLocalizations.of(context).initializationFailed,
                      ),
                    ),
                  );
                }

                // 已设置打开密码且尚未解锁：停在锁屏，验证通过前不进主界面。
                if (_appLockEnabled == true && !_appUnlocked) {
                  return LockScreen(
                    onUnlocked: () => setState(() => _appUnlocked = true),
                  );
                }

                return KeyedSubtree(key: themeKey, child: const MainScreen());
              },
              loading: () => Scaffold(
                backgroundColor: AppTheme.surface0,
                // LayoutBuilder + SingleChildScrollView：无边框/透明窗口首帧可能给出
                // 极小甚至为 0 的高度约束，Center+Column 直接溢出 580px。改为在
                // 约束高度内滚动，彻底消除任意高度下的 RenderFlex overflow。
                body: LayoutBuilder(
                  builder: (context, constraints) => SingleChildScrollView(
                    child: ConstrainedBox(
                      // Column 横轴会收缩到最宽子项宽度，而滚动视口把窄于
                      // 视口的内容贴左放——不加 minWidth splash 就永远挂
                      // 在左边。minWidth 撑满宽度后 crossAxisAlignment
                      // .center 才真正居中；高度方向沿用 minHeight+滚动
                      // 防 0 高度约束下的溢出。
                      constraints: BoxConstraints(
                        minHeight: constraints.maxHeight,
                        minWidth: constraints.maxWidth,
                      ),
                      child: Column(
                        mainAxisAlignment: MainAxisAlignment.center,
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Text(
                            'Elsewhen',
                            style: TextStyle(
                              color: AppTheme.textPrimary,
                              fontSize: 22,
                              letterSpacing: 1.5,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                          const SizedBox(height: 20),
                          SizedBox(
                            width: 20,
                            height: 20,
                            child: CircularProgressIndicator(
                              strokeWidth: 2,
                              color: AppTheme.accentPrimary,
                            ),
                          ),
                          const SizedBox(height: 14),
                          Text(
                            AppLocalizations.of(context).startingApp,
                            style: TextStyle(
                              color: AppTheme.textSecondary,
                              fontSize: 12,
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
              ),
              error: (error, stack) => Scaffold(
                body: Center(
                  // 错误消息可能很长：限宽 + 可滚动，避免小窗口下 Column 溢出。
                  child: SingleChildScrollView(
                    child: Padding(
                      padding: const EdgeInsets.symmetric(horizontal: 32),
                      child: ConstrainedBox(
                        constraints: const BoxConstraints(maxWidth: 560),
                        child: Column(
                          mainAxisAlignment: MainAxisAlignment.center,
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Icon(
                              Icons.error_outline,
                              color: AppTheme.error,
                              size: 48,
                            ),
                            const SizedBox(height: 16),
                            Text(
                              AppLocalizations.of(context).initializationFailed,
                              style: TextStyle(
                                color: AppTheme.error,
                                fontSize: 16,
                              ),
                            ),
                            const SizedBox(height: 8),
                            Text(
                              error.toString(),
                              textAlign: TextAlign.center,
                              style: TextStyle(
                                color: AppTheme.textTertiary,
                                fontSize: 12,
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}
