import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:elsewhen_ui/bridge/api.dart' as api;

import 'support/isolated_bridge.dart';

void main() {
  setUpAll(() async {
    await createIsolatedBridge();
  });
  test('新库首次 Scout 后台检查不用先打开提示词设置', () async {
    expect(await api.tickScoutResearch(), isFalse);
  });
  test('有界证据采集跨真实桥接记录覆盖并拒绝冷却期重复请求', () async {
    final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    addTearDown(() => server.close(force: true));
    var calls = 0;
    server.listen((request) async {
      calls++;
      request.response.headers.contentType = ContentType.html;
      request.response.write(
        '<html><head><title>Pricing</title></head><body>Team plan costs USD 12 per month.</body></html>',
      );
      await request.response.close();
    });
    final url = 'http://127.0.0.1:${server.port}/pricing';
    final capture = jsonDecode(
      await api.collectScoutEvidence(
        instanceId: 'collection-fixture',
        productId: 'product',
        url: url,
      ),
    ) as Map<String, dynamic>;
    expect(capture['status'], 'complete');
    expect(capture['body'], contains('USD 12 per month'));
    final limited = jsonDecode(
      await api.collectScoutEvidence(
        instanceId: 'collection-fixture',
        productId: 'product',
        url: url,
      ),
    ) as Map;
    expect(limited['status'], 'limited');
    expect(calls, 1);
    final metadata = {...capture}..remove('body');
    final saved = jsonDecode(
      await api.saveScoutResearch(
        documentJson: jsonEncode({
          'instance_id': 'collection-fixture',
          'product_id': 'product',
          'title': 'Pricing fixture',
          'state': 'research',
          'materials': [
            {
              'id': 'pricing-v1',
              'type': 'pricing',
              'url': url,
              'body': capture['body'],
              'capture': metadata,
              'facts': {
                'amount': '12',
                'currency': 'USD',
                'billing': 'month',
                'quote': 'USD 12 per month',
              },
            },
          ],
        }),
      ),
    ) as Map;
    final material = (saved['materials'] as List).single as Map;
    expect(material['facts_origin'], 'user-confirmed-source-claim');
    expect(material['content_hash'], isNotEmpty);
    final revisedMaterial = {
      ...material,
      'id': 'pricing-v2',
      'body': 'USD 12 per month',
      'replaces': {
        'id': material['id'],
        'content_hash': material['content_hash'],
      },
    };
    final revised = jsonDecode(
      await api.saveScoutResearch(
        documentJson: jsonEncode({
          ...saved,
          'materials': [revisedMaterial],
        }),
        expectedToken: saved['token'] as String,
      ),
    ) as Map;
    expect(
      (revised['materials'] as List).single['replaces']['id'],
      'pricing-v1',
    );
    expect((revised['materials'] as List).single['body'], 'USD 12 per month');
    final history = jsonDecode(
      await api.scoutEvidenceCoverage(
        instanceId: 'collection-fixture',
        productId: 'product',
      ),
    ) as Map;
    expect((history['requests'] as List).single['status'], 'complete');
    await api.clearScoutMirror();
    final rows = jsonDecode(await api.listScoutResearch()) as List;
    expect(rows.any((r) => r['product_id'] == 'product'), isTrue);
  });
  test('批量评价桥接拒绝不支持的平台且不发请求', () async {
    await expectLater(
      api.collectScoutReviews(
        instanceId: 'reviews-fixture',
        productId: '["chrome","123"]',
        country: 'us',
        page: 1,
      ),
      throwsA(anything),
    );
    await expectLater(
      api.collectScoutReviews(
        instanceId: 'reviews-fixture',
        productId: '["appstore","123"]',
        country: 'us',
        page: 11,
      ),
      throwsA(anything),
    );
    final history = jsonDecode(
      await api.scoutEvidenceCoverage(
        instanceId: 'reviews-fixture',
        productId: '["chrome","123"]',
      ),
    ) as Map;
    expect(history['requests'], isEmpty);
  });
  test('研究经真实桥接保存、冲突拒绝并在清空镜像后可读', () async {
    final document = {
      'instance_id': 'fixture',
      'product_id': '["gumroad","one"]',
      'title': 'Research fixture',
      'state': 'research',
      'question': 'Who pays?',
      'materials': [
        {
          'id': 'e1',
          'url': 'https://example.com/review',
          'body': 'I would pay for team collaboration.',
          'observed_at': '2026-11-17',
          'type': 'review',
        },
      ],
    };
    await api.saveScoutResearchDraft(
      documentJson: jsonEncode({...document, 'question': 'Recover this draft'}),
    );
    await api.clearScoutMirror();
    expect(
      (jsonDecode(
        await api.scoutResearchDraft(
          instanceId: 'fixture',
          productId: '["gumroad","one"]',
        ),
      ) as Map)['question'],
      'Recover this draft',
    );
    final saved = jsonDecode(
      await api.saveScoutResearch(documentJson: jsonEncode(document)),
    ) as Map;
    expect(saved['slug'], startsWith('scout-research-'));
    expect(jsonDecode(await api.scoutResearchDrafts()), isEmpty);
    await api.clearScoutMirror();
    final rows = (jsonDecode(await api.listScoutResearch()) as List)
        .where((r) => r['instance_id'] == 'fixture')
        .toList();
    expect(rows.single['question'], 'Who pays?');
    await expectLater(
      api.saveScoutResearch(documentJson: jsonEncode(document)),
      throwsA(anything),
    );
    await api.saveScoutResearch(
      documentJson: jsonEncode({...document, 'state': 'validating'}),
      expectedToken: saved['token'] as String,
    );
    expect(
      (jsonDecode(await api.listScoutResearch()) as List).singleWhere(
        (r) => r['instance_id'] == 'fixture',
      )['state'],
      'validating',
    );
  });
  test('个人偏好经真实桥接同步文档保存，旧 token 拒绝覆盖', () async {
    expect(jsonDecode(await api.scoutPreferences()), isEmpty);
    final saved = jsonDecode(
      await api.saveScoutPreferences(
        documentJson: jsonEncode({
          'audience': 'Designers',
          'constraints': '2 hours/week',
        }),
      ),
    ) as Map;
    await api.clearScoutMirror();
    expect(
      (jsonDecode(await api.scoutPreferences()) as Map)['audience'],
      'Designers',
    );
    await expectLater(
      api.saveScoutPreferences(documentJson: '{}'),
      throwsA(anything),
    );
    await api.saveScoutPreferences(
      documentJson: '{}',
      expectedToken: saved['token'] as String,
    );
    expect((jsonDecode(await api.scoutPreferences()) as Map)['audience'], '');
  });
}
