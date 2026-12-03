import 'dart:async';
import 'dart:io';

import 'package:elsewhen_ui/utils/desktop_prefs.dart';
import 'package:elsewhen_ui/utils/window_geometry_store.dart';
import 'package:elsewhen_ui/utils/window_service.dart';
import 'package:elsewhen_ui/utils/window_service_desktop.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:window_manager/window_manager.dart';

void main() {
  final binding = TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('window_manager');
  final calls = <String>[];
  var minimized = false;
  var failShow = false;
  Completer<bool>? minimizedResult;

  setUp(() {
    calls.clear();
    minimized = false;
    failShow = false;
    minimizedResult = null;
    binding.defaultBinaryMessenger.setMockMethodCallHandler(
      const MethodChannel('tray_manager'),
      (_) async => null,
    );
    binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, (
      call,
    ) async {
      calls.add(call.method);
      if (call.method == 'isMinimized') {
        return minimizedResult?.future ?? minimized;
      }
      if (call.method == 'show' && failShow) {
        throw PlatformException(code: 'show_failed');
      }
      return null;
    });
  });

  tearDown(() {
    binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, null);
    binding.defaultBinaryMessenger.setMockMethodCallHandler(
      const MethodChannel('tray_manager'),
      null,
    );
  });

  testWidgets('tray restore keeps geometry and resumes the main window', (
    tester,
  ) async {
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
    expect(binding.hasScheduledFrame, isFalse);
    final service = DesktopWindowService();
    addTearDown(service.dispose);
    await service.hideWindow();
    expect(service.currentMode, WindowMode.hidden);
    calls.clear();
    await service.switchToMainMode();
    expect(calls, ['isMinimized', 'show', 'focus']);
    expect(service.currentMode, WindowMode.main);
    expect(binding.hasScheduledFrame, isFalse);
    await tester.pump();
  });

  testWidgets('minimized window is restored before showing and focusing', (
    tester,
  ) async {
    minimized = true;
    final service = DesktopWindowService();
    addTearDown(service.dispose);
    await service.showWindow();
    expect(calls, ['isMinimized', 'restore', 'show', 'focus']);
    await tester.pump();
  });

  testWidgets('concurrent tray requests share one restore sequence', (
    tester,
  ) async {
    minimizedResult = Completer<bool>();
    final service = DesktopWindowService();
    addTearDown(service.dispose);
    final first = service.showWindow();
    final second = service.switchToMainMode();
    expect(identical(first, second), isTrue);
    minimizedResult!.complete(false);
    await Future.wait([first, second]);
    expect(calls, ['isMinimized', 'show', 'focus']);
    await tester.pump();
  });

  testWidgets('failed restore can be retried without hiding the window', (
    tester,
  ) async {
    final service = DesktopWindowService();
    addTearDown(service.dispose);
    failShow = true;
    await expectLater(service.showWindow(), throwsA(isA<PlatformException>()));
    failShow = false;
    await service.showWindow();
    expect(calls, ['isMinimized', 'show', 'isMinimized', 'show', 'focus']);
    await tester.pump();
  });

  testWidgets('window events do not force redundant Dart frames', (
    tester,
  ) async {
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
    final service = DesktopWindowService();
    addTearDown(service.dispose);
    await service.initialize();
    for (final event in ['show', 'restore', 'focus']) {
      expect(binding.hasScheduledFrame, isFalse);
      for (final listener in windowManager.listeners) {
        listener.onWindowEvent(event);
      }
      expect(binding.hasScheduledFrame, isFalse);
      await tester.pump();
    }
    expect(calls, isEmpty);
  });

  testWidgets('restore leaves lifecycle frame scheduling to the engine', (
    tester,
  ) async {
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
    binding.handleAppLifecycleStateChanged(AppLifecycleState.paused);
    addTearDown(
      () => binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed),
    );
    expect(binding.framesEnabled, isFalse);
    final service = DesktopWindowService();
    addTearDown(service.dispose);
    await service.showWindow();
    expect(binding.hasScheduledFrame, isFalse);
    expect(binding.lifecycleState, AppLifecycleState.paused);
    await tester.pump();
  });

  testWidgets(
    'requestClose and didChangeMetrics persist bounds and restoreMainBounds reapplies them',
    (tester) async {
      final dir = Directory.systemTemp.createTempSync('window-bounds-test-');
      addTearDown(() => dir.deleteSync(recursive: true));

      final geometryStore = WindowGeometryStore(directoryOverride: dir.path);
      final prefsStore = DesktopPrefsStore(directoryOverride: dir.path);
      var currentBounds = const Rect.fromLTWH(120, 80, 1120, 760);
      Map<dynamic, dynamic>? restoredArgs;

      binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, (
        call,
      ) async {
        calls.add(call.method);
        switch (call.method) {
          case 'isMinimized':
            return false;
          case 'isMaximized':
          case 'isFullScreen':
            return false;
          case 'getBounds':
            return {
              'x': currentBounds.left,
              'y': currentBounds.top,
              'width': currentBounds.width,
              'height': currentBounds.height,
            };
          case 'setBounds':
            restoredArgs = call.arguments as Map<dynamic, dynamic>;
            return true;
          default:
            return null;
        }
      });
      const screenChannel = MethodChannel(
        'dev.leanflutter.plugins/screen_retriever',
      );
      binding.defaultBinaryMessenger.setMockMethodCallHandler(screenChannel, (
        call,
      ) async {
        if (call.method == 'getAllDisplays') {
          return {
            'displays': [
              {
                'id': '0',
                'name': 'Primary',
                'size': {'width': 1920.0, 'height': 1080.0},
                'visibleSize': {'width': 1920.0, 'height': 1044.0},
                'visiblePosition': {'dx': 0.0, 'dy': 36.0},
                'scaleFactor': 1.0,
              },
            ],
          };
        }
        return null;
      });
      addTearDown(
        () => binding.defaultBinaryMessenger.setMockMethodCallHandler(
          screenChannel,
          null,
        ),
      );

      final service = DesktopWindowService(
        geometryStore: geometryStore,
        prefsStore: prefsStore,
      );
      addTearDown(service.dispose);
      await service.initialize();

      // 1. 引擎尺寸变动（如 Wayland 拖拽改尺寸）：防抖后自动保存。
      binding.handleMetricsChanged();
      await tester.pump(const Duration(milliseconds: 450));
      var saved = geometryStore.load();
      expect(saved, isNotNull);
      expect(saved!.width, 1120);
      expect(saved.height, 760);

      // 2. 点标题栏关闭走 requestClose()（minimizeToTray）：hide 前立即保存最新尺寸。
      currentBounds = const Rect.fromLTWH(200, 120, 980, 680);
      await service.requestClose();
      saved = geometryStore.load();
      expect(saved!.x, 200);
      expect(saved.y, 120);
      expect(saved.width, 980);
      expect(saved.height, 680);

      // 3. 切回主窗再以 CloseAction.quit 退出，退出前同样保存并可恢复。
      await service.showWindow();
      await service.setCloseAction(CloseAction.quit);
      currentBounds = const Rect.fromLTWH(160, 90, 1024, 720);
      await service.requestClose();
      saved = geometryStore.load();
      expect(saved!.x, 160);
      expect(saved.width, 1024);
      expect(saved.height, 720);

      final nextService = DesktopWindowService(
        geometryStore: geometryStore,
        prefsStore: prefsStore,
      );
      addTearDown(nextService.dispose);
      final restored = await nextService.restoreMainBounds();
      expect(restored, isTrue);
      expect(restoredArgs?['x'], 160.0);
      expect(restoredArgs?['y'], 90.0);
      expect(restoredArgs?['width'], 1024.0);
      expect(restoredArgs?['height'], 720.0);
    },
  );
}
