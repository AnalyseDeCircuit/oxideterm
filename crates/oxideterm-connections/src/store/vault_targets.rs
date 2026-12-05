use super::*;
use oxideterm_secret_store::{LegacyReadMode, LegacyVaultTarget};

impl ConnectionStore {
    pub fn legacy_vault_targets(&self, global_proxy_id: Option<&str>) -> Vec<LegacyVaultTarget> {
        let mut targets = vec![LegacyVaultTarget::new(
            CONFIG_KEYCHAIN_SERVICE,
            config_keychain_account(),
            LegacyReadMode::Standard,
        )];
        let mut ids = self.credential_reference_ids();
        ids.insert(GLOBAL_UPSTREAM_PROXY_PASSWORD_KEYCHAIN_ID.into());
        ids.extend(global_proxy_id.map(str::to_owned));
        ids.extend(self.data.synced_global_proxy_reference.iter().cloned());
        // ProxyCommand references are stored locally but excluded from sync inventories.
        let commands = self
            .data
            .connections
            .iter()
            .filter_map(|c| c.proxy_command.as_ref())
            .chain(self.data.standalone_sftp_profiles.iter().flat_map(|p| {
                [
                    p.proxy_command.as_ref(),
                    p.secondary_endpoint
                        .as_ref()
                        .and_then(|e| e.proxy_command.as_ref()),
                ]
                .into_iter()
                .flatten()
            }));
        ids.extend(commands.filter_map(|command| command.keychain_id.clone()));
        targets.extend(
            ids.iter()
                .map(|id| self.keychain.legacy_target(id, LegacyReadMode::Text)),
        );
        targets.extend(
            collect_active_privilege_keychain_ids(&self.data)
                .iter()
                .map(|id| {
                    self.privilege_keychain
                        .legacy_target(id, LegacyReadMode::Text)
                }),
        );
        targets.extend(self.data.managed_ssh_keys.iter().map(|key| {
            self.managed_keychain
                .legacy_target(&key.secret_id, LegacyReadMode::Multiline)
        }));
        targets
    }
}
