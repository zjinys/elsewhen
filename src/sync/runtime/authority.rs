//! Operations requiring the unlocked local authority identity.

use crate::config::AppConfig;
use crate::storage::Store;
use crate::sync::crypto::DeviceIdentity;
use anyhow::{Result, ensure};

/// Load the confirmed session's vault and run `f` with the store and the
/// local signing identity. The vault identity never leaves this scope.
fn with_unlocked_vault<T>(
    config: &AppConfig,
    f: impl FnOnce(&Store, &DeviceIdentity) -> Result<T>,
) -> Result<T> {
    let store = Store::open(&config.database_path)?;
    store.require_local_sync_membership()?;
    let (master, revision, installation) = {
        let all = super::sessions().lock().unwrap_or_else(|p| p.into_inner());
        let Some(session) = all.get(&config.data_dir) else {
            anyhow::bail!("sync_runtime_locked");
        };
        ensure!(
            session.joining.is_none()
                && session.database == config.database_path
                && session.confirmed
                && session.master.is_some()
                && !session.enrollment_busy,
            "sync_runtime_locked"
        );
        (
            session.master.unwrap(),
            session.revision,
            session.installation.clone(),
        )
    };
    let vault = store.load_sync_vault(&installation, &master, revision)?;
    ensure!(vault.revision == revision, "sync_runtime_vault_changed");
    f(&store, vault.identity())
}

pub(crate) fn change_knowledge_language(
    config: &AppConfig,
    locale: &str,
    expected: i64,
) -> Result<()> {
    with_unlocked_vault(config, |store, signer| {
        store.set_knowledge_language_with_signer(locale, expected, Some(signer))?;
        Ok(())
    })
}

/// Owner revokes a roster member. The UI must bind to the revision it
/// displayed; the store fails closed on any concurrent membership change.
pub(crate) fn revoke_member(
    config: &AppConfig,
    device_id: &str,
    expected_revision: u64,
) -> Result<()> {
    with_unlocked_vault(config, |store, signer| {
        store.require_sync_signer(signer)?;
        store.revoke_signed_sync_member(expected_revision, device_id, signer)?;
        Ok(())
    })
}
