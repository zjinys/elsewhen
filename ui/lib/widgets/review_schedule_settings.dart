import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../bridge/api.dart' as api;
import '../bridge/rust_bridge_repository.dart';
import '../l10n/localization.dart';
import '../theme/app_theme.dart';
import '../theme/design_tokens.dart';
import 'app_error_notice.dart';
import 'feedback_toast.dart';

typedef LoadReviewScheduleFn = Future<api.ReviewScheduleSettingsDto> Function();
typedef SaveReviewScheduleFn =
    Future<api.ReviewScheduleSettingsDto> Function(
      api.ReviewScheduleSettingsDto settings,
    );

/// 设置 → 习惯与提醒里的「周期回顾推送」配置块：
/// 日 / 周 / 月各自独立开关与本地触发时机，持久化在 Rust `app_meta`。
class ReviewScheduleSettingsSection extends ConsumerStatefulWidget {
  const ReviewScheduleSettingsSection({
    super.key,
    this.loadSettings,
    this.saveSettings,
  });

  final LoadReviewScheduleFn? loadSettings;
  final SaveReviewScheduleFn? saveSettings;

  @override
  ConsumerState<ReviewScheduleSettingsSection> createState() =>
      _ReviewScheduleSettingsSectionState();
}

class _ReviewScheduleSettingsSectionState
    extends ConsumerState<ReviewScheduleSettingsSection> {
  api.ReviewScheduleSettingsDto? _settings;
  Object? _loadError;
  bool _loading = true;
  bool _saving = false;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    setState(() {
      _loading = true;
      _loadError = null;
    });
    try {
      final loader = widget.loadSettings;
      if (loader != null) {
        final loaded = await loader();
        if (!mounted) return;
        setState(() {
          _settings = loaded;
          _loading = false;
        });
        return;
      }
      final repo = ref.read(storageRepositoryProvider);
      if (repo is! RustBridgeRepository) {
        if (!mounted) return;
        setState(() {
          _settings = null;
          _loading = false;
        });
        return;
      }
      final loaded = await repo.getReviewScheduleSettings();
      if (!mounted) return;
      setState(() {
        _settings = loaded;
        _loading = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _loadError = e;
        _loading = false;
      });
    }
  }

  Future<void> _update(api.ReviewScheduleSettingsDto next) async {
    if (_saving) return;
    final previous = _settings;
    setState(() {
      _settings = next;
      _saving = true;
    });
    try {
      final saver = widget.saveSettings;
      final saved = saver != null
          ? await saver(next)
          : await (ref.read(storageRepositoryProvider) as RustBridgeRepository)
                .setReviewScheduleSettings(next);
      if (!mounted) return;
      setState(() {
        _settings = saved;
        _saving = false;
      });
      FeedbackToast.of(context).show(
        SnackBar(
          content: Text(context.l10n.reviewScheduleSaved),
          behavior: SnackBarBehavior.floating,
        ),
      );
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _settings = previous;
        _saving = false;
      });
      FeedbackToast.of(context).show(
        SnackBar(
          content: AppErrorMessage(
            action: context.l10n.reviewScheduleSaveFailed,
            error: e,
          ),
          behavior: SnackBarBehavior.floating,
        ),
      );
    }
  }

  List<int> _minuteOptions(int current) {
    final base = <int>[0, 15, 30, 45];
    if (!base.contains(current)) {
      base.add(current);
      base.sort();
    }
    return base;
  }

  String _weekdayLabel(BuildContext context, int weekday) {
    return switch (weekday) {
      1 => context.l10n.reviewScheduleWeekdayMon,
      2 => context.l10n.reviewScheduleWeekdayTue,
      3 => context.l10n.reviewScheduleWeekdayWed,
      4 => context.l10n.reviewScheduleWeekdayThu,
      5 => context.l10n.reviewScheduleWeekdayFri,
      6 => context.l10n.reviewScheduleWeekdaySat,
      _ => context.l10n.reviewScheduleWeekdaySun,
    };
  }

  Widget _buildRow({
    required String title,
    required bool enabled,
    required ValueChanged<bool> onToggle,
    required List<Widget> schedulePickers,
  }) {
    return Material(
      color: AppTheme.surface2.withValues(alpha: 0.45),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(AppTheme.radiusMedium),
        side: BorderSide(color: AppTheme.surface3),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: AppTheme.space4,
          vertical: AppTheme.space3,
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Expanded(
                  child: Text(
                    title,
                    style: TextStyle(
                      color: AppTheme.textPrimary,
                      fontSize: TypographyTokens.secondary,
                      fontWeight: FontWeight.w500,
                    ),
                  ),
                ),
                Switch(value: enabled, onChanged: _saving ? null : onToggle),
              ],
            ),
            if (enabled) ...[
              const SizedBox(height: AppTheme.space2),
              Wrap(
                spacing: AppTheme.space2,
                runSpacing: AppTheme.space2,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  Text(
                    context.l10n.reviewScheduleTriggerTime,
                    style: TextStyle(
                      color: AppTheme.textTertiary,
                      fontSize: TypographyTokens.micro,
                    ),
                  ),
                  ...schedulePickers,
                ],
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _timePickers({
    required int hour,
    required int minute,
    required ValueChanged<int> onHourChanged,
    required ValueChanged<int> onMinuteChanged,
  }) {
    final textStyle = TextStyle(
      color: AppTheme.textSecondary,
      fontSize: TypographyTokens.secondary,
      fontFeatures: const [FontFeature.tabularFigures()],
    );
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        DropdownButton<int>(
          value: hour,
          underline: const SizedBox.shrink(),
          style: textStyle,
          items: [
            for (var h = 0; h < 24; h++)
              DropdownMenuItem(
                value: h,
                child: Text(context.l10n.reviewScheduleHourUnit(h)),
              ),
          ],
          onChanged: _saving
              ? null
              : (v) {
                  if (v != null) onHourChanged(v);
                },
        ),
        const SizedBox(width: AppTheme.space1),
        DropdownButton<int>(
          value: minute,
          underline: const SizedBox.shrink(),
          style: textStyle,
          items: [
            for (final m in _minuteOptions(minute))
              DropdownMenuItem(
                value: m,
                child: Text(context.l10n.reviewScheduleMinuteUnit(m)),
              ),
          ],
          onChanged: _saving
              ? null
              : (v) {
                  if (v != null) onMinuteChanged(v);
                },
        ),
      ],
    );
  }

  api.ReviewScheduleSettingsDto _copyWith(
    api.ReviewScheduleSettingsDto s, {
    bool? dailyEnabled,
    int? dailyHour,
    int? dailyMinute,
    bool? weeklyEnabled,
    int? weeklyWeekday,
    int? weeklyHour,
    int? weeklyMinute,
    bool? monthlyEnabled,
    int? monthlyDay,
    int? monthlyHour,
    int? monthlyMinute,
  }) {
    return api.ReviewScheduleSettingsDto(
      dailyEnabled: dailyEnabled ?? s.dailyEnabled,
      dailyHour: dailyHour ?? s.dailyHour,
      dailyMinute: dailyMinute ?? s.dailyMinute,
      weeklyEnabled: weeklyEnabled ?? s.weeklyEnabled,
      weeklyWeekday: weeklyWeekday ?? s.weeklyWeekday,
      weeklyHour: weeklyHour ?? s.weeklyHour,
      weeklyMinute: weeklyMinute ?? s.weeklyMinute,
      monthlyEnabled: monthlyEnabled ?? s.monthlyEnabled,
      monthlyDay: monthlyDay ?? s.monthlyDay,
      monthlyHour: monthlyHour ?? s.monthlyHour,
      monthlyMinute: monthlyMinute ?? s.monthlyMinute,
    );
  }

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          context.l10n.reviewScheduleSettingsSubtitle,
          style: TextStyle(
            color: AppTheme.textSecondary,
            fontSize: TypographyTokens.secondary,
            height: 1.6,
          ),
        ),
        const SizedBox(height: AppTheme.space3),
        if (_loading)
          const Padding(
            padding: EdgeInsets.symmetric(vertical: AppTheme.space4),
            child: Center(child: CircularProgressIndicator(strokeWidth: 2)),
          )
        else if (_loadError != null)
          Row(
            children: [
              Expanded(
                child: Text(
                  context.errorMessage(
                    context.l10n.load,
                    _loadError!,
                    log: false,
                  ),
                  style: TextStyle(
                    color: AppTheme.error,
                    fontSize: TypographyTokens.micro,
                  ),
                ),
              ),
              TextButton.icon(
                onPressed: _load,
                icon: Icon(Icons.refresh, size: DesignTokens.iconMicro),
                label: Text(context.l10n.retry),
              ),
            ],
          )
        else if (_settings == null)
          Text(
            context.l10n.reviewScheduleUnavailable,
            style: TextStyle(
              color: AppTheme.textTertiary,
              fontSize: TypographyTokens.micro,
            ),
          )
        else ...[
          _buildRow(
            title: context.l10n.reviewScheduleDaily,
            enabled: _settings!.dailyEnabled,
            onToggle: (v) => _update(_copyWith(_settings!, dailyEnabled: v)),
            schedulePickers: [
              _timePickers(
                hour: _settings!.dailyHour,
                minute: _settings!.dailyMinute,
                onHourChanged: (h) =>
                    _update(_copyWith(_settings!, dailyHour: h)),
                onMinuteChanged: (m) =>
                    _update(_copyWith(_settings!, dailyMinute: m)),
              ),
            ],
          ),
          const SizedBox(height: AppTheme.space2),
          _buildRow(
            title: context.l10n.reviewScheduleWeekly,
            enabled: _settings!.weeklyEnabled,
            onToggle: (v) => _update(_copyWith(_settings!, weeklyEnabled: v)),
            schedulePickers: [
              DropdownButton<int>(
                value: _settings!.weeklyWeekday,
                underline: const SizedBox.shrink(),
                style: TextStyle(
                  color: AppTheme.textSecondary,
                  fontSize: TypographyTokens.secondary,
                ),
                items: [
                  for (var wd = 1; wd <= 7; wd++)
                    DropdownMenuItem(
                      value: wd,
                      child: Text(_weekdayLabel(context, wd)),
                    ),
                ],
                onChanged: _saving
                    ? null
                    : (v) {
                        if (v != null) {
                          _update(_copyWith(_settings!, weeklyWeekday: v));
                        }
                      },
              ),
              _timePickers(
                hour: _settings!.weeklyHour,
                minute: _settings!.weeklyMinute,
                onHourChanged: (h) =>
                    _update(_copyWith(_settings!, weeklyHour: h)),
                onMinuteChanged: (m) =>
                    _update(_copyWith(_settings!, weeklyMinute: m)),
              ),
            ],
          ),
          const SizedBox(height: AppTheme.space2),
          _buildRow(
            title: context.l10n.reviewScheduleMonthly,
            enabled: _settings!.monthlyEnabled,
            onToggle: (v) => _update(_copyWith(_settings!, monthlyEnabled: v)),
            schedulePickers: [
              DropdownButton<int>(
                value: _settings!.monthlyDay.clamp(1, 28),
                underline: const SizedBox.shrink(),
                style: TextStyle(
                  color: AppTheme.textSecondary,
                  fontSize: TypographyTokens.secondary,
                  fontFeatures: const [FontFeature.tabularFigures()],
                ),
                items: [
                  for (var d = 1; d <= 28; d++)
                    DropdownMenuItem(
                      value: d,
                      child: Text(context.l10n.reviewScheduleDayUnit(d)),
                    ),
                ],
                onChanged: _saving
                    ? null
                    : (v) {
                        if (v != null) {
                          _update(_copyWith(_settings!, monthlyDay: v));
                        }
                      },
              ),
              _timePickers(
                hour: _settings!.monthlyHour,
                minute: _settings!.monthlyMinute,
                onHourChanged: (h) =>
                    _update(_copyWith(_settings!, monthlyHour: h)),
                onMinuteChanged: (m) =>
                    _update(_copyWith(_settings!, monthlyMinute: m)),
              ),
            ],
          ),
        ],
      ],
    );
  }
}
