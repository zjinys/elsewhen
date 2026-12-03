import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../bridge/api.dart' as api;

typedef TranslateText = Future<String> Function({
  required String text,
  required String targetLocale,
});

final textTranslationProvider = Provider<TranslateText>(
  (ref) => api.translateText,
);
