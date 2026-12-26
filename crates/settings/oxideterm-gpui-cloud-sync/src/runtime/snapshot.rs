use oxideterm_cloud_sync::SyncScope;
use std::sync::Arc;

use super::*;

pub struct CloudSyncSources<'a> {
    pub cloud_sync: &'a Entity<CloudSyncWorkspaceEntity>,
    pub connection_store: &'a ConnectionStore,
    pub settings_store: &'a SettingsStore,
    pub forwarding_registry: &'a ForwardingRegistry,
}

pub struct CloudSyncDiffRenderData {
    pub local_snapshot: Result<Arc<CloudSyncLocalSnapshot>, Arc<str>>,
    pub local_field_diff: Option<Arc<CloudSyncLocalFieldDiffSnapshot>>,
    pub upload_diff_items: Arc<Vec<CloudSyncSectionDiffItem>>,
    pub upload_sensitive_summary: Option<String>,
}

impl CloudSyncSources<'_> {
    pub fn diff_render_data(
        &self,
        keys: &oxideterm_ai::AiProviderKeyStore,
        i18n: &I18n,
        cx: &App,
    ) -> CloudSyncDiffRenderData {
        let sync = self.cloud_sync.read(cx);
        let state = sync.controller.store.state();
        let local_snapshot = self.cloud_sync_local_snapshot(state, cx);
        let upload_diff_items = local_snapshot
            .as_ref()
            .map(|snapshot| self.cloud_sync_upload_diff_items_cached(snapshot, state, cx))
            .unwrap_or_default();
        let upload_sensitive_summary = sync.view.upload_selection.as_ref().and_then(|selection| {
            cloud_sync_upload_sensitive_summary(
                selection,
                self.connection_store,
                self.settings_store.settings(),
                keys,
                i18n,
            )
        });
        let view = &sync.view;
        let scope = if view.causal_summary.is_some() {
            None
        } else if let Some(CloudSyncPendingPreview::Structured(preview)) =
            view.pending_preview.as_deref()
        {
            let mut scope = normalize_sync_scope(Some(&state.sync_scope), &[]);
            let selection = view.preview_selection.as_ref();
            scope.sync_connections = (preview.connections_snapshot.is_some()
                || preview.standalone_sftp_profiles_snapshot.is_some())
                && selection.is_none_or(|s| s.import_connections);
            scope.sync_forwards =
                preview.forwards_snapshot.is_some() && selection.is_none_or(|s| s.import_forwards);
            scope.sync_quick_commands = preview.quick_commands_snapshot_json.is_some()
                && selection.is_none_or(|s| s.import_quick_commands);
            scope.sync_serial_profiles = preview.serial_profiles_snapshot.is_some()
                && selection.is_none_or(|s| s.import_serial_profiles);
            scope.sync_container_profiles = preview.container_profiles_snapshot.is_some()
                && selection.is_none_or(|s| s.import_container_profiles);
            scope.sync_ble_profiles = preview.ble_profiles_snapshot.is_some()
                && selection.is_none_or(|s| s.import_ble_profiles);
            scope.sync_telnet_profiles = preview.telnet_profiles_snapshot.is_some()
                && selection.is_none_or(|s| s.import_telnet_profiles);
            scope.sync_mosh_profiles = preview.mosh_profiles_snapshot.is_some()
                && selection.is_none_or(|s| s.import_mosh_profiles);
            scope.sync_et_profiles = preview.et_profiles_snapshot.is_some()
                && selection.is_none_or(|s| s.import_et_profiles);
            scope.sync_remote_desktop_profiles = preview.remote_desktop_profiles_snapshot.is_some()
                && selection.is_none_or(|s| s.import_remote_desktop_profiles);
            scope.sync_app_settings &= selection.is_none_or(|s| s.import_app_settings);
            scope.app_settings_sections.retain(|id| {
                preview.app_settings_sections.contains_key(id)
                    && selection.is_none_or(|s| s.selected_app_settings_sections.contains(id))
            });
            Some(scope)
        } else if matches!(
            view.upload_preview,
            Some(CloudSyncPendingPreview::Structured(_))
        ) {
            let raw = view
                .upload_selection
                .as_ref()
                .map(|s| s.raw_scope(&state.sync_scope));
            Some(normalize_sync_scope(
                Some(raw.as_ref().unwrap_or(&state.sync_scope)),
                &[],
            ))
        } else {
            None
        };
        let local_field_diff = if let Some(scope) = scope {
            Some(self.field_diff_snapshot(scope, cx))
        } else {
            view.field_diff_cache.borrow_mut().take();
            None
        };
        CloudSyncDiffRenderData {
            local_snapshot,
            local_field_diff,
            upload_diff_items,
            upload_sensitive_summary,
        }
    }

    pub(super) fn cloud_sync_local_snapshot(
        &self,
        state: &CloudSyncPersistedState,
        cx: &App,
    ) -> Result<Arc<CloudSyncLocalSnapshot>, Arc<str>> {
        let generation = self
            .cloud_sync
            .read(cx)
            .view
            .snapshot_cache_generation
            .get();
        if let Some(cache) = self
            .cloud_sync
            .read(cx)
            .view
            .local_snapshot_cache
            .borrow()
            .as_ref()
        {
            if cache.generation == generation {
                return cache.result.clone();
            }
        }
        let result = build_local_snapshot(
            self.connection_store,
            self.forwarding_registry,
            self.settings_store,
            state.last_synced_structured_state.as_ref(),
            Some(&state.sync_scope),
        )
        .map(Arc::new)
        .map_err(|error| Arc::<str>::from(error.to_string()));
        *self
            .cloud_sync
            .read(cx)
            .view
            .local_snapshot_cache
            .borrow_mut() = Some(CloudSyncLocalSnapshotCache {
            generation,
            result: result.clone(),
        });
        result
    }

    fn cloud_sync_upload_diff_items_cached(
        &self,
        snapshot: &CloudSyncLocalSnapshot,
        state: &CloudSyncPersistedState,
        cx: &App,
    ) -> Arc<Vec<CloudSyncSectionDiffItem>> {
        let generation = self
            .cloud_sync
            .read(cx)
            .view
            .snapshot_cache_generation
            .get();
        if let Some(cache) = self
            .cloud_sync
            .read(cx)
            .view
            .upload_diff_cache
            .borrow()
            .as_ref()
        {
            if cache.generation == generation {
                return cache.items.clone();
            }
        }
        let items = Arc::new(cloud_sync_upload_diff_items(snapshot, state));
        *self.cloud_sync.read(cx).view.upload_diff_cache.borrow_mut() =
            Some(CloudSyncUploadDiffCache {
                generation,
                items: items.clone(),
            });
        items
    }

    pub fn invalidate_cloud_sync_snapshot_caches(&self, cx: &App) {
        // Source mutations advance one explicit generation so render-time cache
        // hits never need to rescan stores or query filesystem metadata.
        let view = &self.cloud_sync.read(cx).view;
        view.snapshot_cache_generation
            .set(view.snapshot_cache_generation.get().wrapping_add(1));
        view.local_snapshot_cache.borrow_mut().take();
        view.upload_diff_cache.borrow_mut().take();
        view.field_diff_cache.borrow_mut().take();
    }

    pub(super) fn field_diff_snapshot(
        &self,
        scope: SyncScope,
        cx: &App,
    ) -> Arc<CloudSyncLocalFieldDiffSnapshot> {
        let cache = &self.cloud_sync.read(cx).view.field_diff_cache;
        if let Some((cached_scope, snapshot)) = cache.borrow().as_ref()
            && *cached_scope == scope
        {
            return snapshot.clone();
        }
        let app_settings_sections =
            if scope.sync_app_settings && !scope.app_settings_sections.is_empty() {
                let selected = scope.app_settings_sections.iter().cloned().collect();
                oxideterm_settings::export_oxide_settings_snapshot_json(
                    self.settings_store.settings(),
                    Some(&selected),
                    scope.include_local_terminal_env_vars,
                )
                .map(|json| {
                    oxideterm_connections::oxide_file::preview_oxide_app_settings_sections(&json)
                })
                .unwrap_or_default()
            } else {
                Vec::new()
            };
        let store = self.connection_store;
        let snapshot = Arc::new(CloudSyncLocalFieldDiffSnapshot {
            connections: scope
                .sync_connections
                .then(|| store.export_saved_connections_snapshot().ok())
                .flatten(),
            forwards: scope
                .sync_forwards
                .then(|| {
                    self.forwarding_registry
                        .export_saved_forwards_snapshot()
                        .ok()
                })
                .flatten(),
            quick_commands: scope
                .sync_quick_commands
                .then(|| oxideterm_quick_commands::load_snapshot(self.settings_store.path()).ok())
                .flatten(),
            serial_profiles: scope
                .sync_serial_profiles
                .then(|| store.export_serial_profiles_snapshot().ok())
                .flatten(),
            container_profiles: scope
                .sync_container_profiles
                .then(|| store.export_container_profiles_snapshot().ok())
                .flatten(),
            ble_profiles: scope
                .sync_ble_profiles
                .then(|| store.export_ble_profiles_snapshot().ok())
                .flatten(),
            standalone_sftp_profiles: scope
                .sync_connections
                .then(|| store.export_standalone_sftp_profiles_snapshot().ok())
                .flatten(),
            telnet_profiles: scope
                .sync_telnet_profiles
                .then(|| store.export_telnet_profiles_snapshot().ok())
                .flatten(),
            mosh_profiles: scope
                .sync_mosh_profiles
                .then(|| store.export_mosh_profiles_snapshot().ok())
                .flatten(),
            et_profiles: scope
                .sync_et_profiles
                .then(|| store.export_et_profiles_snapshot().ok())
                .flatten(),
            remote_desktop_profiles: scope
                .sync_remote_desktop_profiles
                .then(|| store.export_remote_desktop_profiles_snapshot().ok())
                .flatten(),
            app_settings_sections,
        });
        *cache.borrow_mut() = Some((scope, snapshot.clone()));
        snapshot
    }
}

fn cloud_sync_upload_sensitive_summary(
    selection: &CloudSyncUploadSelection,
    connections: &ConnectionStore,
    settings: &PersistedSettings,
    keys: &oxideterm_ai::AiProviderKeyStore,
    i18n: &I18n,
) -> Option<String> {
    if !selection.sync_sensitive_credentials {
        return None;
    }
    let connection_ids = connections
        .connections()
        .iter()
        .map(|connection| connection.id.clone())
        .filter(|connection_id| {
            selection.sync_connections
                && selection
                    .selected_connection_ids
                    .as_ref()
                    .is_none_or(|ids| ids.contains(connection_id))
        })
        .collect::<Vec<_>>();
    let portable_secret_count = oxideterm_ai::provider_views(&settings.ai.providers)
        .into_iter()
        .filter(|provider| keys.has_provider_key(&provider.id))
        .count()
        + oxideterm_cloud_sync::profile_credential_count_for_scope(
            connections,
            settings,
            &oxideterm_cloud_sync::normalize_sync_scope(
                Some(&selection.raw_scope(&Default::default())),
                &[],
            ),
            &selection.item_filter(),
        );
    let preflight = oxideterm_connections::oxide_file::preflight_export(
        connections,
        &connection_ids,
        true,
        true,
        portable_secret_count,
    );
    let summary = replace(
        i18n,
        "plugin.cloud_sync.preview.sensitive_upload_summary",
        &[
            (
                "passwords",
                preflight.connections_with_passwords.to_string(),
            ),
            ("keyPassphrases", preflight.key_passphrase_count.to_string()),
            ("managedKeys", preflight.managed_key_count.to_string()),
            (
                "managedKeyPassphrases",
                preflight.managed_key_passphrase_count.to_string(),
            ),
            (
                "portableSecrets",
                preflight.portable_secret_count.to_string(),
            ),
        ],
    );
    let common_count = if selection.sync_connections && selection.selected_connection_ids.is_none()
    {
        connections
            .list_privilege_credentials(oxideterm_connections::SSH_COMMON_PRIVILEGE_SCOPE_ID)
            .map(|credentials| credentials.len())
            .unwrap_or(0)
    } else {
        0
    };
    Some(if common_count > 0 {
        format!(
            "{summary}\n{}: {common_count}",
            i18n.t("settings_view.privilege_credentials.ssh_common_scope")
        )
    } else {
        summary
    })
}
