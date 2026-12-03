part of '../settings_screen.dart';

//! 设置 → 提醒：集中管理周期回顾主动推送及其他后续提醒类偏好。

extension _RemindersTab on _SettingsScreenState {
  Widget _buildRemindersTab() {
    return SingleChildScrollView(
      padding: const EdgeInsets.all(AppTheme.space6),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          _buildSection(
            title: context.l10n.reviewScheduleSettingsTitle,
            icon: Icons.event_repeat_outlined,
            child: const ReviewScheduleSettingsSection(),
          ),
        ],
      ),
    );
  }
}
