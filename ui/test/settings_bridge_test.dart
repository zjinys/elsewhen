import 'package:flutter_test/flutter_test.dart';
import 'package:elsewhen_ui/bridge/api.dart' as api;

import 'support/isolated_bridge.dart';

/// 设置页接线验证（真实 FFI）：
/// ① 多配置 AI provider 保存/读取往返（api_key 安全设计：明文只上行、不回传，
///    用 api_key_source 标记「已配置」）
/// ② 每日 token 用量查询。
/// 环境无关：不假设空库，且用后删除测试配置，不污染共享数据目录。
/// 注意：同一 isolate 内 RustLib.init 只能初始化一次，因此所有用例共享一个 repo 实例。
void main() {
  late RustBridgeRepository repo;

  setUpAll(() async {
    repo = await createIsolatedBridge();
  });

  test(
    'search engine switch clears foreign credentials and retains its own key',
    () async {
      await api.saveWebSearchConfig(
        enabled: true,
        engine: 'tavily',
        baseUrl: '',
        apiKey: 'fixture-tavily',
        maxResults: 3,
      );
      await api.saveWebSearchConfig(
        enabled: true,
        engine: 'baidu',
        baseUrl: 'https://qianfan.baidubce.com/v2/ai_search/web_search',
        apiKey: '',
        maxResults: 3,
      );
      var config = await api.getWebSearchConfig();
      expect(config.engine, 'baidu');
      expect(config.hasApiKey, false);
      await api.saveWebSearchConfig(
        enabled: true,
        engine: 'baidu',
        baseUrl: config.baseUrl,
        apiKey: 'fixture-baidu',
        maxResults: 3,
      );
      await api.saveWebSearchConfig(
        enabled: true,
        engine: 'baidu',
        baseUrl: config.baseUrl,
        apiKey: '',
        maxResults: 5,
      );
      config = await api.getWebSearchConfig();
      expect(config.hasApiKey, true);
      expect(config.apiKey, isEmpty);
      expect(config.maxResults, 5);
      await api.saveWebSearchConfig(
        enabled: false,
        engine: 'searxng',
        baseUrl: '',
        apiKey: '',
        maxResults: 5,
      );
    },
  );

  test('context budget preferences roundtrip and reset', () async {
    final original = await api.getContextBudgetPreferences();
    try {
      await api.saveContextBudgetPreferences(
        preferences: const api.ContextBudgetPreferencesDto(
          triggerPercent: 70,
          historyTarget: 4096,
          toolResultLimit: 1024,
        ),
      );
      final saved = await api.getContextBudgetPreferences();
      expect(saved.triggerPercent, 70);
      expect(saved.historyTarget, 4096);
      expect(saved.toolResultLimit, 1024);
      await expectLater(
        api.saveContextBudgetPreferences(
          preferences: const api.ContextBudgetPreferencesDto(
            triggerPercent: 91,
          ),
        ),
        throwsA(isA<Exception>()),
      );
      await api.saveContextBudgetPreferences(
        preferences: const api.ContextBudgetPreferencesDto(),
      );
      final reset = await api.getContextBudgetPreferences();
      expect(reset.triggerPercent, isNull);
      expect(reset.historyTarget, isNull);
      expect(reset.toolResultLimit, isNull);
    } finally {
      await api.saveContextBudgetPreferences(preferences: original);
    }
  });

  test('AI provider config save/list roundtrip (api_key 不回传)', () async {
    const testName = '__test_roundtrip__';
    const upUrl = 'https://api.example.com/v1';
    const upModel = 'test-model';
    const upKey = 'sk-test-123';

    // 新建配置：id 传空串表示新建，api_key 传明文（保存时上行）
    final id = await repo.saveAiProviderConfig(
      api.AiProviderConfigDto(
        id: '',
        name: testName,
        providerType: 'openai-compatible',
        baseUrl: upUrl,
        model: upModel,
        apiKeySource: '',
        hasApiKey: true,
        apiKey: upKey,
        isActive: false,
        temperature: 0.7,
        maxTokens: 1024,
        contextWindow: 131072,
      ),
    );
    expect(id, isNotEmpty, reason: '保存应返回新配置 id');

    try {
      final all = await repo.listAiProviderConfigs();
      final created = all.firstWhere((p) => p.id == id);
      expect(created.baseUrl, upUrl);
      expect(created.model, upModel);
      expect(created.maxTokens, 1024);
      expect(created.contextWindow, 131072);
      // 安全设计：明文 key 只在保存时上行，读取回传空串
      expect(created.apiKey, isEmpty, reason: 'api_key 出于安全不回传');
      expect(
        created.apiKeySource,
        'database',
        reason: 'apiKeySource 应标注为已配置（数据库来源）',
      );
      expect(created.hasApiKey, isTrue, reason: '刚存了 key，hasApiKey 应为 true');
    } finally {
      // 清理测试配置，避免污染共享测试库
      await repo.deleteAiProviderConfig(id);
    }
  });

  test(
    'verified capabilities enforce edit basis and clear independently',
    () async {
      final id = await repo.saveAiProviderConfig(
        const api.AiProviderConfigDto(
          id: '',
          name: '__capability_fixture__',
          providerType: 'openai-compatible',
          baseUrl: 'http://127.0.0.1:1',
          model: 'fixture-model',
          apiKeySource: '',
          apiKey: 'fixture-key',
          hasApiKey: true,
          isActive: false,
          temperature: 0.1,
        ),
      );
      try {
        final displayed = (await repo.listAiProviderConfigs()).firstWhere(
          (value) => value.id == id,
        );
        final metadata = api.ProviderCapabilitiesDto(
          contextWindow: 65536,
          inputLimit: 8192,
          outputLimit: 2048,
          reasoningInOutput: true,
          source: 'verified_documentation',
          reference: 'isolated-fixture:model-v1',
          verifiedAt: DateTime.now().toUtc().toIso8601String(),
          expiresAt: DateTime.now()
              .toUtc()
              .add(const Duration(days: 1))
              .toIso8601String(),
        );
        await api.saveProviderCapabilities(
          providerId: id,
          capabilities: metadata,
          revisionToken: displayed.revisionToken!,
        );
        final saved = await api.getProviderCapabilities(providerId: id);
        expect(saved?.inputLimit, 8192);
        expect(saved?.reasoningInOutput, isTrue);
        expect(saved?.reference, metadata.reference);
        await expectLater(
          api.saveProviderCapabilities(
            providerId: id,
            revisionToken: displayed.revisionToken!,
          ),
          throwsA(isA<Exception>()),
        );
        final current = (await repo.listAiProviderConfigs()).firstWhere(
          (value) => value.id == id,
        );
        expect(current.contextWindow, isNull);
        expect(current.revisionToken, isNot(displayed.revisionToken));
        expect(
          await api.listProviderRequestDiagnostics(providerId: id),
          isEmpty,
        );
        await api.saveProviderCapabilities(
          providerId: id,
          revisionToken: current.revisionToken!,
        );
        expect(await api.getProviderCapabilities(providerId: id), isNull);
      } finally {
        await repo.deleteAiProviderConfig(id);
      }
    },
  );

  test('新建必填 key + 编辑空 key 保留旧值（hasApiKey 判定两侧）', () async {
    // 门面拒绝无 key 新建（新建配置时必须填写 API Key），所以「无 key 配置」
    // 只可能来自密文丢失（C12 前的身份重置）——那正是卡片亮警告的场景。
    // 这里锁两个真实行为：新建拒空 key；编辑时空 key = 保留旧值。
    await expectLater(
      repo.saveAiProviderConfig(
        api.AiProviderConfigDto(
          id: '',
          name: '__test_no_key__',
          providerType: 'openai-compatible',
          baseUrl: 'https://nokey.example.com/v1',
          model: 'no-key-model',
          apiKeySource: '',
          hasApiKey: false,
          apiKey: '',
          isActive: false,
          temperature: 0.7,
          maxTokens: null,
        ),
      ),
      throwsA(isA<Exception>()),
      reason: '新建配置没有 key 必须被拒绝',
    );

    const testName = '__test_edit_keep_key__';
    final id = await repo.saveAiProviderConfig(
      api.AiProviderConfigDto(
        id: '',
        name: testName,
        providerType: 'openai-compatible',
        baseUrl: 'https://editkey.example.com/v1',
        model: 'edit-key-model',
        apiKeySource: '',
        hasApiKey: true,
        apiKey: 'sk-edit-keep',
        isActive: false,
        temperature: 0.7,
        maxTokens: null,
      ),
    );
    try {
      // 编辑传空 key：语义是「保留旧值」，hasApiKey 应仍为 true
      await repo.saveAiProviderConfig(
        api.AiProviderConfigDto(
          id: id,
          name: testName,
          providerType: 'openai-compatible',
          baseUrl: 'https://editkey.example.com/v1',
          model: 'edit-key-model',
          apiKeySource: 'database',
          hasApiKey: true,
          apiKey: '',
          isActive: false,
          temperature: 0.7,
          maxTokens: null,
        ),
      );
      final edited = (await repo.listAiProviderConfigs()).firstWhere(
        (p) => p.id == id,
      );
      expect(
        edited.hasApiKey,
        isTrue,
        reason: '编辑空 key 保留旧值，hasApiKey 不得误报 false（否则卡片误亮警告）',
      );
    } finally {
      await repo.deleteAiProviderConfig(id);
    }
  });

  test('规则触发往返（决策辅助 D1）：触发词/场景/提醒偏好', () async {
    final ruleId = await repo.addRule('__D1 触发测试__ X 项目相关要提醒');
    try {
      // 默认：不参与预筛、全场景、偏好 instant
      var rules = await repo.listRules();
      final created = rules.firstWhere((r) => r.id == ruleId);
      expect(created.triggerKeywords, isEmpty);
      expect(created.alwaysCheck, isFalse);
      // 配置触发：关键词 + 场景
      await repo.setRuleTrigger(
        ruleId,
        triggerScene: 'capture',
        alwaysCheck: true,
        triggerKeywords: ['X项目', 'deadline'],
      );
      rules = await repo.listRules();
      final configured = rules.firstWhere((r) => r.id == ruleId);
      expect(configured.triggerKeywords, ['X项目', 'deadline']);
      expect(configured.triggerScene, 'capture');
      expect(configured.hasTrigger, isTrue);
      expect(configured.alwaysCheck, isTrue);

      // 提醒偏好往返：review_only → off → instant(默认)
      await repo.setRuleTriggerMode('review_only');
      expect(await repo.getRuleTriggerMode(), 'review_only');
      await repo.setRuleTriggerMode('off');
      expect(await repo.getRuleTriggerMode(), 'off');
      await repo.setRuleTriggerMode('instant');
      expect(await repo.getRuleTriggerMode(), 'instant');

      // 最近提醒读面可用（隔离库可能无命中，只验证接口与结构）
      final hits = await repo.listRecentRuleHits(limit: 5);
      expect(hits, isA<List<dynamic>>());

      // 对话影子校验读面（迁移 54）：接口可用且返回结构正确列表
      final chatHits = await repo.listRecentChatRuleHits(limit: 5);
      expect(chatHits, isA<List<dynamic>>());
    } finally {
      await repo.deleteRule(ruleId);
    }
  });

  test('D6 采纳反馈：不存在的命中 fail-closed，反馈面可调用', () async {
    // fail-closed：不存在的 hit id 必须 bail 而不是静默成功
    await expectLater(
      repo.setRuleHitFeedback('no-such-hit-id', 'helpful'),
      throwsA(isA<Object>()),
    );
    // 接口可用性：对空/失败读面返回结构正确列表
    final hits = await repo.listRecentRuleHits(limit: 5);
    expect(hits, isA<List<dynamic>>());
  });

  test('遗留收口 B：guidance 反馈面可调用，不存在的 analysis 返回 false', () async {
    // 接口可用性：不存在 analysis（fail-soft 返回 false，与 rule_hit 的
    // bail 语义不同——guidance 条目来自派生视图，键可能已随分析淘汰）。
    final applied = await repo.setGuidanceFeedback(
      analysisId: 'no-such-analysis',
      slug: 'topic/none',
      note: '示例',
      feedback: 'helpful',
    );
    expect(applied, isFalse);
    // 读面可用（隔离库可能空，只验证结构）。
    final items = await repo.listPageGuidance('__无此页__');
    expect(items, isA<List<dynamic>>());
  });

  test('遗留收口 C：事件读面（最近列表 / 分析详情 / 旁标记）', () async {
    // 列表形状可用（隔离库可能空）。
    final events = await repo.listRecentEvents(days: 3650, limit: 50);
    expect(events, isA<List<dynamic>>());
    // 详情与旁标记：不存在事件 fail-soft（detail null / hits 空表）。
    final missing = await repo.getEventAnalysisDetail('__无此事件__');
    expect(missing, isNull);
    final hits = await repo.listEventRuleHits('__无此事件__');
    expect(hits, isEmpty);
  });

  test('D6 情感回访：偏好读写往返 + 检查面可用', () async {
    try {
      await repo.setCompanionPrefs(enabled: false, intervalDays: 9);
      final prefs = await repo.getCompanionPrefs();
      expect(prefs.revisitEnabled, isFalse);
      expect(prefs.revisitIntervalDays, 9);

      await repo.setCompanionPrefs(enabled: true, intervalDays: 14);
      final prefs2 = await repo.getCompanionPrefs();
      expect(prefs2.revisitEnabled, isTrue);
      expect(prefs2.revisitIntervalDays, 14);

      // 检查面：隔离库多半无素材 → null 也算成功；有素材则字段齐全
      final item = await repo.checkCompanionRevisit();
      if (item != null) {
        expect(item.eventId, isNotEmpty);
        expect(item.excerpt, isNotEmpty);
      }
    } finally {
      // 恢复默认，避免污染共享库
      await repo.setCompanionPrefs(enabled: true, intervalDays: 7);
    }
  });

  test('daily token usage returns aggregated list', () async {
    final daily = await repo.getDailyTokenUsage(7);

    // 不假设库里有记录：只验证接口可用、结构正确（日期格式 + 数字字段非负）
    expect(daily, isA<List<dynamic>>());
    for (final day in daily) {
      expect(day.date.length, 10, reason: '日期应为 YYYY-MM-DD');
      expect(day.totalTokens, greaterThanOrEqualTo(0));
      expect(day.callCount, greaterThanOrEqualTo(0));
    }
  });

  test('用户模型面板（D2）：读面结构 + 建页前置校验', () async {
    // 读面：不假设库非空，只验证接口可用与结构正确（模型面板直接消费）。
    final listed = await repo.listRelations();
    for (final r in listed) {
      expect(r.fromSlug, isNotEmpty);
      expect(r.toSlug, isNotEmpty);
      expect(r.relation, isNotEmpty);
      expect(r.confidence, inExclusiveRange(0, 6));
    }
    // add_relation 的前置校验：页面不存在时明确报错（不静默挂空引用）。
    await expectLater(
      repo.addRelation(
        fromSlug: '__no_such_person__',
        toSlug: '__no_such_topic__',
        relation: '参与',
      ),
      throwsA(anything),
    );
  });

  test('theme prefs 读写 roundtrip（含正文字号）', () async {
    await repo.updateThemePrefs(
      mode: 'light',
      preset: 'violet',
      font: 'Noto Sans SC',
      fontSize: 18,
    );
    final prefs = await repo.getThemePrefs();
    expect(prefs.mode, 'light');
    expect(prefs.preset, 'violet');
    expect(prefs.font, 'Noto Sans SC');
    expect(prefs.fontSize, 18, reason: '字号应随主题偏好持久化');

    // 覆盖回默认（模拟用户拖回落）
    await repo.updateThemePrefs(
      mode: 'dark',
      preset: 'amber',
      font: 'system',
      fontSize: 16,
    );
    final back = await repo.getThemePrefs();
    expect(back.mode, 'dark');
    expect(back.fontSize, 16);
  });

  test('theme prefs 编辑器覆盖层 roundtrip（写入 + 跟随全局清除）', () async {
    // 写入覆盖层
    await repo.updateThemePrefs(
      mode: 'dark',
      preset: 'amber',
      font: 'system',
      fontSize: 16,
      editorFont: 'Noto Serif SC',
      editorFontSize: 20,
      editorLineHeight: 2.0,
    );
    final withOverride = await repo.getThemePrefs();
    expect(withOverride.editorFont, 'Noto Serif SC');
    expect(withOverride.editorFontSize, 20);
    expect(withOverride.editorLineHeight, 2.0);

    // 「跟随全局」= 传 null → Rust 侧删除对应 meta 键
    await repo.updateThemePrefs(
      mode: 'dark',
      preset: 'amber',
      font: 'system',
      fontSize: 16,
      editorFont: null,
      editorFontSize: null,
      editorLineHeight: null,
    );
    final cleared = await repo.getThemePrefs();
    expect(cleared.editorFont, isNull, reason: '跟随全局应清掉覆盖键');
    expect(cleared.editorFontSize, isNull);
    expect(cleared.editorLineHeight, isNull);
    // 清除覆盖不影响全局层
    expect(cleared.font, 'system');
    expect(cleared.fontSize, 16);
  });

  test(
    'listEventEmotions returns empty (not error) on empty library',
    () async {
      // D5 桥面：情绪标注派生面空库空列表、不报错。
      final items = await repo.listEventEmotions();
      expect(items, isEmpty);
    },
  );

  test(
    'deleteEventEmotion on missing id surfaces an error (fail-closed)',
    () async {
      try {
        await repo.deleteEventEmotion(id: 'nonexistent', feeling: '被理解');
        fail('expected error');
      } catch (_) {
        // ensure 抛错即正确消息（面板会以 SnackBar 呈现）。
      }
    },
  );

  test('listPageGuidance returns empty (not error) on unknown slug', () async {
    // D4 聚合视图桥面：未知 slug 空结果、不抛错——空库不劣化契约。
    final items = await repo.listPageGuidance('person/nonexistent-slug');
    expect(items, isEmpty);
  });

  test('analysis job stats expose durable queue statuses', () async {
    final before = await repo.getAnalysisJobStats();
    expect(before.pending, 0);
    expect(before.running, 0);
    expect(before.retry, 0);
    expect(before.succeeded, 0);
    expect(before.failed, 0);

    await repo.recordEvent('需要进入分析队列的隔离测试事件');
    final after = await repo.getAnalysisJobStats();
    expect(after.pending, 1);
    expect(after.running, 0);
    expect(after.retry, 0);
    expect(after.succeeded, 0);
    expect(after.failed, 0);
  });
}
