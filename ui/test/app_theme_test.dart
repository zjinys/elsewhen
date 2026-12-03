import 'dart:async';

import 'package:elsewhen_ui/models/conversation.dart' show Message, MessageRole;
import 'package:elsewhen_ui/models/settings.dart'
    show AppFonts, AppThemeMode, AppThemePreset;
import 'package:elsewhen_ui/theme/app_theme.dart';
import 'package:elsewhen_ui/theme/chat_bubble_style.dart';
import 'package:elsewhen_ui/theme/content_font.dart';
import 'package:elsewhen_ui/theme/design_tokens.dart';
import 'package:elsewhen_ui/utils/system_fonts.dart';
import 'package:elsewhen_ui/widgets/markdown_view.dart';
import 'package:elsewhen_ui/widgets/message_tree_view.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';

/// 在独立 zone 中运行主题测试，避免异步异常污染其它测试。
Future<void> swallowFontLoadErrors(FutureOr<void> Function() body) {
  return runZonedGuarded(
    () async {
      await body();
      // 给 zone 内 pending 的字体加载失败一个落地的机会
      await Future<void>.delayed(const Duration(milliseconds: 100));
    },
    (error, stack) {
      expect(
        error.toString(),
        anyOf(contains('font'), contains('Font')),
        reason: '只应吞掉字体加载错误，其它错误要暴露',
      );
    },
  )!.then((_) {});
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('对话框圆角跟随设计令牌（radiusMedium=12），不用 M3 默认 28', () async {
    await swallowFontLoadErrors(() {
      for (final brightness in [Brightness.light, Brightness.dark]) {
        final theme = AppTheme.buildTheme(AppThemePreset.indigo, brightness);
        final shape = theme.dialogTheme.shape;
        expect(shape, isA<RoundedRectangleBorder>());
        expect(
          (shape! as RoundedRectangleBorder).borderRadius,
          BorderRadius.circular(AppTheme.radiusMedium),
        );
      }
    });
  });

  test('界面字体固定：textTheme 恒为 uiFont，回退链含中文字体', () async {
    await swallowFontLoadErrors(() {
      final body = AppTheme.buildTheme(
        AppThemePreset.amber,
        Brightness.dark,
      ).textTheme.bodyLarge!;
      expect(body.fontFamily, AppFonts.uiFont);
      expect(
        body.fontFamilyFallback,
        containsAll(AppFonts.cjkFallback),
        reason: '显式中文回退，避免平台自选回退字体',
      );
    });
  });

  group('内容字体作用域', () {
    // 测试环境不枚举真实字体（SystemFontService 里 [listFonts] 特判跳过），
    // 播种“本机已安装”索引，让 Noto 字体走「已安装 → 生效」路径。
    setUp(() {
      SystemFontService.instance.debugSeedFileIndex({
        'Noto Serif SC': '/fake/system/NotoSerifSC.otf',
      });
    });

    Future<({String? content, String? ui, String? markdown})> pump(
      WidgetTester tester,
      String stored,
    ) async {
      await tester.pumpWidget(
        ContentFont(
          family: resolveFontFamily(stored, fallback: AppFonts.defaultFont),
          child: MaterialApp(
            theme: AppTheme.buildTheme(AppThemePreset.amber, Brightness.dark),
            home: Scaffold(
              body: Column(
                children: [
                  const Text('界面'),
                  const ContentFontScope(child: Text('内容')),
                  const MarkdownView(markdown: 'Markdown 段落'),
                ],
              ),
            ),
          ),
        ),
      );
      String? familyOf(String text) {
        final el = tester.element(find.text(text));
        return DefaultTextStyle.of(el).style.fontFamily;
      }

      final rich = tester.widget<RichText>(
        find.byWidgetPredicate(
          (w) => w is RichText && w.text.toPlainText().contains('Markdown 段落'),
        ),
      );
      return (
        content: familyOf('内容'),
        ui: familyOf('界面'),
        markdown: rich.text.style?.fontFamily,
      );
    }

    testWidgets('本地字体：内容区与 Markdown 生效，界面不变', (tester) async {
      final r = await pump(tester, 'local:Noto Serif SC');
      expect(r.content, 'Noto Serif SC');
      expect(r.markdown, 'Noto Serif SC');
      expect(r.ui, AppFonts.uiFont, reason: '界面文案不受内容字体影响');
    });

    testWidgets('system：内容区回到平台字体，界面仍为 uiFont', (tester) async {
      final r = await pump(tester, AppFonts.system);
      expect(r.content, 'Roboto', reason: '平台 typography 的默认字体族');
      expect(r.markdown, 'Roboto');
      expect(r.ui, AppFonts.uiFont);
    });
  });

  test('AppFonts.normalize：旧机器名与空值映射到家族名，其余透传', () {
    expect(AppFonts.normalize(''), 'Inter');
    expect(AppFonts.normalize('inter'), 'Inter');
    expect(AppFonts.normalize('notoSansSc'), 'Noto Sans SC');
    expect(AppFonts.normalize('notoSerifSc'), 'Noto Serif SC');
    expect(AppFonts.normalize('system'), 'system');
    expect(AppFonts.normalize('LXGW WenKai'), 'LXGW WenKai');
    expect(AppFonts.displayNameOf('system'), '系统默认');
    expect(AppFonts.displayNameOf('Inter'), 'Inter');
  });

  test('浅色模式卡片用白底微描边，accentInk 与遮罩按亮度自适应', () async {
    await swallowFontLoadErrors(() {
      final lightTheme = AppTheme.buildTheme(
        AppThemePreset.amber,
        Brightness.light,
      );
      AppTheme.apply(Brightness.light, accent: lightTheme.colorScheme.primary);
      expect(lightTheme.cardTheme.color, AppThemePalette.light.surface1);
      expect(
        AppTheme.accentInk.computeLuminance(),
        lessThan(AppTheme.accentPrimary.computeLuminance()),
      );
      expect(
        ShadowTokens.barrierColor(false).a,
        lessThan(ShadowTokens.barrierColor(true).a),
      );
      AppTheme.apply(Brightness.dark);
    });
  });

  testWidgets('MessageTreeView 在浅色模式下使用深色主文字而非硬编码灰白字', (tester) async {
    final lightTheme = AppTheme.buildTheme(
      AppThemePreset.indigo,
      Brightness.light,
    );
    AppTheme.apply(Brightness.light, accent: lightTheme.colorScheme.primary);
    addTearDown(() => AppTheme.apply(Brightness.dark));

    await tester.pumpWidget(
      MaterialApp(
        theme: lightTheme,
        home: Scaffold(
          body: MessageTreeView(
            messages: [
              Message(
                id: 'm1',
                conversationId: 'c1',
                role: MessageRole.user,
                content: '浅色可读性检查',
                createdAt: DateTime(2026, 11, 25, 18, 0),
              ),
            ],
          ),
        ),
      ),
    );

    final content = tester.widget<Text>(find.text('浅色可读性检查'));
    expect(content.style?.color, AppThemePalette.light.textPrimary);
  });

  group('护眼柔暗（softDark）主题', () {
    double contrast(Color a, Color b) {
      final l1 = a.computeLuminance();
      final l2 = b.computeLuminance();
      final hi = l1 > l2 ? l1 : l2;
      final lo = l1 > l2 ? l2 : l1;
      return (hi + 0.05) / (lo + 0.05);
    }

    test('色板对比度在护眼区间且三级文字达标', () {
      const p = AppThemePalette.softDark;
      expect(
        p.surface0.computeLuminance(),
        greaterThan(AppThemePalette.dark.surface0.computeLuminance()),
      );
      final primaryCr = contrast(p.textPrimary, p.surface1);
      expect(primaryCr, greaterThan(9.0));
      expect(primaryCr, lessThan(12.5));
      expect(contrast(p.textSecondary, p.surface1), greaterThan(4.5));
      expect(contrast(p.textTertiary, p.surface1), greaterThan(4.5));
      expect(contrast(p.error, p.surface1), greaterThan(4.5));
    });

    test('buildTheme / apply / 玻璃参数按 variant 独立生效', () async {
      await swallowFontLoadErrors(() {
        addTearDown(
          () => AppTheme.apply(Brightness.dark, variant: AppThemeVariant.dark),
        );
        for (final preset in AppThemePreset.values) {
          final softTheme = AppTheme.buildTheme(
            preset,
            Brightness.dark,
            variant: AppThemeVariant.softDark,
          );
          expect(softTheme.brightness, Brightness.dark);
          expect(
            softTheme.scaffoldBackgroundColor,
            AppThemePalette.softDark.surface0,
          );
          expect(softTheme.cardTheme.color, AppThemePalette.softDark.surface2);
          final navColor = softTheme.navigationDrawerTheme.indicatorColor!;
          expect(
            navColor.toARGB32(),
            softTheme.colorScheme.primary.withValues(alpha: 0.14).toARGB32(),
          );
          final focused =
              softTheme.inputDecorationTheme.focusedBorder!
                  as OutlineInputBorder;
          expect(focused.borderSide.color, softTheme.colorScheme.primary);
          final softTokens = softTheme.extension<AppDesignTheme>()!;
          final darkTokens = AppDesignTheme.resolve(
            brightness: Brightness.dark,
            isMobile: false,
            variant: AppThemeVariant.dark,
          );
          expect(softTokens.isDark, isTrue);
          expect(
            softTokens.glassFillOpacity,
            greaterThan(darkTokens.glassFillOpacity),
          );
          expect(
            softTokens.glassBorderOpacity,
            lessThan(darkTokens.glassBorderOpacity),
          );
        }

        AppTheme.apply(Brightness.dark, variant: AppThemeVariant.softDark);
        expect(AppTheme.variant, AppThemeVariant.softDark);
        expect(AppTheme.brightness, Brightness.dark);
        expect(AppTheme.surface1, AppThemePalette.softDark.surface1);
        expect(
          AppTheme.knowledgeColor('person'),
          isNot(const Color(0xFF818CF8)),
        );
      });
    });

    testWidgets('MessageTreeView 在柔暗模式下渲染柔暗主文字色', (tester) async {
      final softTheme = AppTheme.buildTheme(
        AppThemePreset.indigo,
        Brightness.dark,
        variant: AppThemeVariant.softDark,
      );
      AppTheme.apply(
        Brightness.dark,
        accent: softTheme.colorScheme.primary,
        variant: AppThemeVariant.softDark,
      );
      addTearDown(
        () => AppTheme.apply(Brightness.dark, variant: AppThemeVariant.dark),
      );

      await tester.pumpWidget(
        MaterialApp(
          theme: softTheme,
          home: Scaffold(
            body: MessageTreeView(
              messages: [
                Message(
                  id: 'm-soft',
                  conversationId: 'c1',
                  role: MessageRole.user,
                  content: '柔暗可读性检查',
                  createdAt: DateTime(2026, 12, 2, 10, 55),
                ),
              ],
            ),
          ),
        ),
      );

      final content = tester.widget<Text>(find.text('柔暗可读性检查'));
      expect(content.style?.color, AppThemePalette.softDark.textPrimary);
      expect(AppThemeMode.softDark.name, 'softDark');
      expect(AppThemeMode.softDark.displayName, isNotEmpty);

      final ctx = tester.element(find.byType(MessageTreeView));
      final bubbleStyle = ChatBubbleStyle.of(ctx);
      expect(bubbleStyle.palette.surface2, AppThemePalette.softDark.surface2);
      expect(
        bubbleStyle.assistantCard().color,
        AppThemePalette.softDark.surface2,
      );
      expect(bubbleStyle.userBubble(outlined: true).boxShadow?.first.blurRadius, 4);
    });
  });
}
