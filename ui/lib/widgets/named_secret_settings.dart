import 'app_error_notice.dart';
import '../l10n/notice_messages.dart';

import 'package:material_ui/material_ui.dart';

import '../bridge/api.dart' as api;
import '../l10n/localization.dart';
import '../theme/app_theme.dart';
import '../theme/design_tokens.dart';

class NamedSecretSettings extends StatefulWidget {
  const NamedSecretSettings({super.key});
  @override
  State<NamedSecretSettings> createState() => _NamedSecretSettingsState();
}

class _NamedSecretSettingsState extends State<NamedSecretSettings> {
  late Future<List<api.NamedSecretDto>> items;
  @override
  void initState() {
    super.initState();
    reload();
  }

  void reload() {
    items = api.listNamedSecrets();
  }

  void error(Object e) {
    if (mounted) {
      showAppError(context, context.l10n.save, e);
    }
  }

  Future<void> edit([api.NamedSecretDto? item]) async {
    final name = TextEditingController(text: item?.name);
    final title = TextEditingController(text: item?.title);
    final value = TextEditingController();
    bool hidden = true;
    bool extract = false;
    bool saving = false;
    String? formError;
    final route = DialogRoute<void>(
      context: context,
      builder: (dialogContext) => StatefulBuilder(
        builder: (context, update) => AlertDialog(
          title: Text(
            item == null ? context.l10n.addSecret : context.l10n.editSecret,
          ),
          content: SizedBox(
            width: 420,
            child: SingleChildScrollView(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  TextField(
                    controller: name,
                    enabled: item == null,
                    decoration: InputDecoration(
                      labelText: context.l10n.secretCodeRequired,
                      helperText: item == null
                          ? context.l10n.secretCodeCreateHint
                          : context.l10n.secretCodeEditHint,
                    ),
                  ),
                  const SizedBox(height: 16),
                  TextField(
                    controller: title,
                    maxLength: 128,
                    decoration: InputDecoration(
                      labelText: context.l10n.nameRequired,
                      hintText: context.l10n.secretNameHint,
                    ),
                  ),
                  const SizedBox(height: 8),
                  TextField(
                    controller: value,
                    obscureText: hidden,
                    enableSuggestions: false,
                    autocorrect: false,
                    decoration: InputDecoration(
                      labelText: item == null
                          ? context.l10n.secretValueRequired
                          : context.l10n.newSecretValueOptional,
                      hintText: item == null
                          ? null
                          : context.l10n.keepSecretValueHint,
                      suffixIcon: IconButton(
                        onPressed: () => update(() => hidden = !hidden),
                        icon: Icon(
                          hidden ? Icons.visibility : Icons.visibility_off,
                        ),
                      ),
                    ),
                  ),
                  if (item == null)
                    CheckboxListTile(
                      contentPadding: EdgeInsets.zero,
                      title: Text(context.l10n.replaceMatchingCredentials),
                      subtitle: Text(context.l10n.matchingCredentialsHint),
                      value: extract,
                      onChanged: (v) => update(() => extract = v ?? false),
                    ),
                  if (item != null)
                    Padding(
                      padding: const EdgeInsets.only(top: 16),
                      child: Text(
                        item.references.isEmpty
                            ? context.l10n.notReferenced
                            : context.l10n.secretUsedBy(
                                item.references.join(
                                  context.l10n.listSeparator,
                                ),
                              ),
                      ),
                    ),
                  if (formError != null)
                    Padding(
                      padding: const EdgeInsets.only(top: 12),
                      child: AppErrorMessage(
                        action: context.l10n.save,
                        error: formError!,
                        style: TextStyle(
                          color: Theme.of(context).colorScheme.error,
                        ),
                      ),
                    ),
                ],
              ),
            ),
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(dialogContext),
              child: Text(context.l10n.cancel),
            ),
            FilledButton(
              onPressed: saving
                  ? null
                  : () async {
                      if (title.text.trim().isEmpty) {
                        update(
                          () => formError = appNotice('nameRequiredError'),
                        );
                        return;
                      }
                      if (item == null &&
                          (name.text.trim().isEmpty || value.text.isEmpty)) {
                        update(
                          () => formError = appNotice('secretFieldsRequired'),
                        );
                        return;
                      }
                      update(() {
                        saving = true;
                        formError = null;
                      });
                      try {
                        if (item != null) {
                          await api.editNamedSecret(
                            name: item.name,
                            title: title.text.trim(),
                            value: value.text.isEmpty ? null : value.text,
                          );
                        } else if (extract) {
                          await api.extractNamedSecret(
                            name: name.text.trim(),
                            title: title.text,
                            value: value.text,
                          );
                        } else {
                          await api.saveNamedSecret(
                            name: name.text.trim(),
                            title: title.text,
                            value: value.text,
                          );
                        }
                        if (dialogContext.mounted) Navigator.pop(dialogContext);
                        if (mounted) setState(reload);
                      } catch (e) {
                        if (dialogContext.mounted) {
                          update(() {
                            saving = false;
                            formError = appFailure(e);
                          });
                        }
                      }
                    },
              child: Text(saving ? context.l10n.saving : context.l10n.save),
            ),
          ],
        ),
      ),
    );
    await Navigator.of(context).push(route);
    await route.completed;
    name.dispose();
    title.dispose();
    value.dispose();
  }

  Future<void> remove(api.NamedSecretDto item) async {
    final ok = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(context.l10n.deleteSecretTitle),
        content: Text(
          item.references.isEmpty
              ? context.l10n.deleteSecretConfirmation(item.name)
              : context.l10n.secretStillUsedBy(
                  item.references.join(context.l10n.listSeparator),
                ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: Text(context.l10n.cancel),
          ),
          TextButton(
            onPressed: () => Navigator.pop(context, true),
            child: Text(context.l10n.delete),
          ),
        ],
      ),
    );
    if (ok == true) {
      try {
        await api.deleteNamedSecret(name: item.name, force: true);
        if (mounted) setState(reload);
      } catch (e) {
        error(e);
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final dark = Theme.of(context).brightness == Brightness.dark;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        LayoutBuilder(
          builder: (context, constraints) {
            final description = Text(
              context.l10n.secretVaultDescription,
              style: TextStyle(
                fontSize: TypographyTokens.secondary,
                height: 1.5,
                color: AppTheme.textSecondary,
              ),
            );
            final addButton = FilledButton.tonalIcon(
              onPressed: edit,
              icon: const Icon(Icons.add, size: 17),
              label: Text(context.l10n.addSecret),
              style: FilledButton.styleFrom(
                visualDensity: VisualDensity.compact,
                padding: const EdgeInsets.symmetric(
                  horizontal: 14,
                  vertical: 10,
                ),
              ),
            );
            if (constraints.maxWidth >= 520) {
              return Row(
                crossAxisAlignment: CrossAxisAlignment.center,
                children: [
                  Expanded(child: description),
                  const SizedBox(width: 16),
                  addButton,
                ],
              );
            }
            return Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [description, const SizedBox(height: 12), addButton],
            );
          },
        ),
        const SizedBox(height: 16),
        FutureBuilder<List<api.NamedSecretDto>>(
          future: items,
          builder: (context, snapshot) {
            if (snapshot.hasError) {
              return AppErrorMessage(
                action: context.l10n.load,
                error: snapshot.error!,
              );
            }
            if (!snapshot.hasData) return const LinearProgressIndicator();
            final list = snapshot.data!;
            if (list.isEmpty) {
              return Container(
                width: double.infinity,
                padding: const EdgeInsets.symmetric(
                  horizontal: 16,
                  vertical: 20,
                ),
                decoration: BoxDecoration(
                  color: AppTheme.surface2.withValues(alpha: dark ? 0.65 : 0.9),
                  borderRadius: BorderRadius.circular(12),
                  border: DesignTokens.hairlineBorder(dark),
                ),
                child: Row(
                  children: [
                    Icon(
                      Icons.key_off_outlined,
                      size: DesignTokens.icon,
                      color: AppTheme.textTertiary,
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: Text(
                        context.l10n.notReferenced,
                        style: TextStyle(
                          fontSize: TypographyTokens.secondary,
                          color: AppTheme.textSecondary,
                        ),
                      ),
                    ),
                  ],
                ),
              );
            }
            return Column(
              children: [
                for (final (i, s) in list.indexed) ...[
                  if (i > 0) const SizedBox(height: 8),
                  _SecretItemCard(
                    secret: s,
                    dark: dark,
                    onEdit: () => edit(s),
                    onDelete: () => remove(s),
                  ),
                ],
              ],
            );
          },
        ),
      ],
    );
  }
}

class _SecretItemCard extends StatelessWidget {
  final api.NamedSecretDto secret;
  final bool dark;
  final VoidCallback onEdit;
  final VoidCallback onDelete;

  const _SecretItemCard({
    required this.secret,
    required this.dark,
    required this.onEdit,
    required this.onDelete,
  });

  @override
  Widget build(BuildContext context) {
    final inUse = secret.references.isNotEmpty;
    final title = secret.title.isEmpty ? secret.name : secret.title;
    return Container(
      padding: const EdgeInsets.fromLTRB(14, 12, 8, 12),
      decoration: BoxDecoration(
        color: AppTheme.surface2.withValues(alpha: dark ? 0.85 : 1.0),
        borderRadius: BorderRadius.circular(12),
        border: DesignTokens.hairlineBorder(dark),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.center,
        children: [
          Container(
            width: 32,
            height: 32,
            decoration: BoxDecoration(
              color: inUse
                  ? AppTheme.accentPrimary.withValues(alpha: 0.14)
                  : AppTheme.surface3.withValues(alpha: 0.7),
              borderRadius: BorderRadius.circular(8),
            ),
            child: Icon(
              Icons.vpn_key_outlined,
              size: 16,
              color: inUse ? AppTheme.accentPrimary : AppTheme.textTertiary,
            ),
          ),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Wrap(
                  spacing: 8,
                  runSpacing: 4,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Text(
                      title,
                      style: TextStyle(
                        fontSize: TypographyTokens.body,
                        fontWeight: FontWeight.w600,
                        color: AppTheme.textPrimary,
                      ),
                    ),
                    Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 7,
                        vertical: 2,
                      ),
                      decoration: BoxDecoration(
                        color: AppTheme.surface3.withValues(alpha: 0.8),
                        borderRadius: BorderRadius.circular(6),
                        border: DesignTokens.hairlineBorder(dark),
                      ),
                      child: Text(
                        secret.name,
                        style: TextStyle(
                          fontSize: TypographyTokens.micro,
                          fontFamily: 'monospace',
                          color: AppTheme.textSecondary,
                        ),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 7),
                if (!inUse)
                  Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 7,
                      vertical: 2,
                    ),
                    decoration: BoxDecoration(
                      color: AppTheme.surface3.withValues(alpha: 0.55),
                      borderRadius: BorderRadius.circular(6),
                    ),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Icon(
                          Icons.link_off,
                          size: 11,
                          color: AppTheme.textTertiary,
                        ),
                        const SizedBox(width: 4),
                        Text(
                          context.l10n.notReferenced,
                          style: TextStyle(
                            fontSize: TypographyTokens.micro,
                            color: AppTheme.textTertiary,
                          ),
                        ),
                      ],
                    ),
                  )
                else
                  Wrap(
                    spacing: 6,
                    runSpacing: 6,
                    children: [
                      for (final reference in secret.references)
                        Container(
                          padding: const EdgeInsets.symmetric(
                            horizontal: 7,
                            vertical: 2,
                          ),
                          decoration: BoxDecoration(
                            color: AppTheme.accentPrimary.withValues(
                              alpha: dark ? 0.12 : 0.08,
                            ),
                            borderRadius: BorderRadius.circular(6),
                            border: Border.all(
                              color: AppTheme.accentPrimary.withValues(
                                alpha: dark ? 0.25 : 0.18,
                              ),
                              width: 0.5,
                            ),
                          ),
                          child: Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              Icon(
                                Icons.link,
                                size: 11,
                                color: AppTheme.accentPrimary,
                              ),
                              const SizedBox(width: 4),
                              Flexible(
                                child: Text(
                                  reference,
                                  overflow: TextOverflow.ellipsis,
                                  style: TextStyle(
                                    fontSize: TypographyTokens.micro,
                                    color: AppTheme.textSecondary,
                                  ),
                                ),
                              ),
                            ],
                          ),
                        ),
                    ],
                  ),
              ],
            ),
          ),
          const SizedBox(width: 4),
          IconButton(
            tooltip: context.l10n.editSecret,
            onPressed: onEdit,
            icon: Icon(
              Icons.edit_outlined,
              size: DesignTokens.icon,
              color: AppTheme.textSecondary,
            ),
          ),
          IconButton(
            tooltip: context.l10n.delete,
            onPressed: onDelete,
            icon: Icon(
              Icons.delete_outline,
              size: DesignTokens.icon,
              color: AppTheme.textSecondary,
            ),
          ),
        ],
      ),
    );
  }
}
