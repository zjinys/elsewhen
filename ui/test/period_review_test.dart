import 'dart:convert';

import 'package:elsewhen_ui/bridge/api.dart' as api;
import 'package:elsewhen_ui/models/conversation.dart';
import 'package:elsewhen_ui/providers/goal_provider.dart';
import 'package:elsewhen_ui/providers/wiki_provider.dart';
import 'package:elsewhen_ui/screens/settings_screen.dart';
import 'package:elsewhen_ui/widgets/message_area.dart';
import 'package:elsewhen_ui/widgets/review_schedule_settings.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/localizations.dart';

void main() {
  Message reviewMessage(String content) => Message(
    id: 'rev-1',
    conversationId: 'main',
    role: MessageRole.assistant,
    content: content,
    createdAt: DateTime(2026, 11, 28, 21, 5),
    kind: 'period_review',
    messageRef: 'review:day:2026-11-28',
  );

  Map<String, dynamic> samplePayload() => {
    'schema_version': 'period-review-v1',
    'period_type': 'day',
    'period': '2026-11-28',
    'start_date': '2026-11-28',
    'end_date': '2026-11-28',
    'generated_at': '2026-11-28T13:05:00Z',
    'event_count': 4,
    'todo_done_count': 2,
    'sample_event_count': 4,
    'by_event_type': [],
    'by_project': [],
    'headline': '主对话回顾链路打通，目标按计划推进',
    'execution_summary': '完成 4 条研发事件并收尾 2 项待办，聚焦核心目标交付。',
    'goal_alignments': [
      {
        'goal_id': 'goal-1',
        'goal_phase': 'near',
        'goal_content': '上线个人知识系统',
        'status': 'on_track',
        'assessment': '已完成卡片设计与测试验证，符合当前里程碑。',
        'next_step': '完成周报配置联调',
      },
    ],
    'off_goal_note': '零星杂务占用了约 20 分钟。',
    'provenance': '由 AI 对照 1 项活跃目标整理 · 已读 4/4 条本地记录，统计来自本地账本（待办完成日按最近更新时间计）',
  };

  testWidgets('PeriodReviewBubble 渲染结构化目标对照卡并支持跳转目标页', (
    tester,
  ) async {
    final container = ProviderContainer();
    addTearDown(container.dispose);

    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp(
          localizationsDelegates: appTestLocalizationDelegates,
          locale: const Locale('zh'),
          supportedLocales: const [Locale('zh'), Locale('en')],
          home: Scaffold(
            body: SingleChildScrollView(
              child: PeriodReviewBubble(
                message: reviewMessage(
                  'period-review-v1\n${jsonEncode(samplePayload())}',
                ),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pump();

    expect(find.text('日回顾'), findsOneWidget);
    expect(find.text('2026-11-28'), findsOneWidget);
    expect(find.text('4 条记录 · 完成 2 项待办'), findsOneWidget);
    expect(find.text('主对话回顾链路打通，目标按计划推进'), findsOneWidget);
    expect(find.text('上线个人知识系统'), findsOneWidget);
    expect(find.text('稳步推进'), findsOneWidget);
    expect(find.text('下一步：完成周报配置联调'), findsOneWidget);
    expect(find.text('零星杂务占用了约 20 分钟。'), findsOneWidget);
    expect(find.textContaining('本地账本'), findsOneWidget);

    await tester.tap(find.text('上线个人知识系统'));
    await tester.pump();
    expect(container.read(sidebarTabProvider), SidebarTab.goal);
    expect(container.read(selectedGoalIdProvider), 'goal-1');
    expect(find.text('继续追问'), findsNothing);
    expect(tester.takeException(), isNull);
  });

  testWidgets('PeriodReviewBubble 英文渲染且异常载荷静默降级', (tester) async {
    await tester.pumpWidget(
      ProviderScope(
        child: MaterialApp(
          localizationsDelegates: appTestLocalizationDelegates,
          locale: const Locale('en'),
          supportedLocales: const [Locale('zh'), Locale('en')],
          home: Scaffold(
            body: Column(
              children: [
                PeriodReviewBubble(
                  message: reviewMessage(
                    'period-review-v1\n${jsonEncode(samplePayload())}',
                  ),
                ),
                PeriodReviewBubble(message: reviewMessage('corrupt-payload')),
              ],
            ),
          ),
        ),
      ),
    );
    await tester.pump();

    expect(find.text('Daily review'), findsOneWidget);
    expect(find.text('4 events · 2 completed todos'), findsOneWidget);
    expect(find.text('On track'), findsOneWidget);
    expect(find.text('corrupt-payload'), findsNothing);
    expect(tester.takeException(), isNull);
  });

  testWidgets('ReviewScheduleSettingsSection 展示开关/时间并在修改后回调保存', (
    tester,
  ) async {
    var current = const api.ReviewScheduleSettingsDto(
      dailyEnabled: true,
      dailyHour: 21,
      dailyMinute: 0,
      weeklyEnabled: true,
      weeklyWeekday: 1,
      weeklyHour: 8,
      weeklyMinute: 0,
      monthlyEnabled: true,
      monthlyDay: 1,
      monthlyHour: 8,
      monthlyMinute: 0,
    );
    api.ReviewScheduleSettingsDto? savedDto;

    await tester.pumpWidget(
      ProviderScope(
        child: MaterialApp(
          localizationsDelegates: appTestLocalizationDelegates,
          locale: const Locale('zh'),
          supportedLocales: const [Locale('zh'), Locale('en')],
          home: Scaffold(
            body: SingleChildScrollView(
              padding: const EdgeInsets.all(16),
              child: ReviewScheduleSettingsSection(
                loadSettings: () async => current,
                saveSettings: (next) async {
                  current = next;
                  savedDto = next;
                  return next;
                },
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('日回顾'), findsOneWidget);
    expect(find.text('周回顾'), findsOneWidget);
    expect(find.text('月回顾'), findsOneWidget);
    expect(find.byType(Switch), findsNWidgets(3));
    expect(find.text('21 时'), findsOneWidget);
    expect(find.text('周一'), findsOneWidget);
    expect(find.text('1 日'), findsOneWidget);

    // 关闭「日回顾」开关，时间选择器应随之收起并触发保存。
    await tester.tap(find.byType(Switch).first);
    await tester.pumpAndSettle();
    expect(savedDto?.dailyEnabled, isFalse);
    expect(find.text('21 时'), findsNothing);
    expect(tester.takeException(), isNull);
  });

  testWidgets('SettingsScreen 独立「提醒」tab 承载周期回顾推送设置', (tester) async {
    await tester.binding.setSurfaceSize(const Size(1200, 900));
    addTearDown(() => tester.binding.setSurfaceSize(null));

    await tester.pumpWidget(
      ProviderScope(
        child: MaterialApp(
          localizationsDelegates: appTestLocalizationDelegates,
          locale: const Locale('zh'),
          supportedLocales: const [Locale('zh'), Locale('en')],
          home: const SettingsScreen(),
        ),
      ),
    );
    await tester.pump();

    expect(find.text('习惯'), findsOneWidget);
    expect(find.text('提醒'), findsOneWidget);

    await tester.tap(find.text('提醒'));
    await tester.pumpAndSettle();
    expect(find.text('周期回顾推送'), findsOneWidget);
    expect(find.byType(ReviewScheduleSettingsSection), findsOneWidget);
    expect(tester.takeException(), isNull);
  });
}
