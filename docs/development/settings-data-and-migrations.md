# Settings, data, and migrations

[简体中文](zh-Hans/settings-data-and-migrations.md)

Before adding a settings field, decide whether it belongs to one window, one device, or another device running a released build. These lifetimes determine the writer and the compatibility obligations.

## Find the owning store

| Data | Owner | Boundary |
| --- | --- | --- |
| Desktop preferences | [SettingsStore](../../crates/settings/oxideterm-settings/src/store.rs), [persisted model](../../crates/settings/oxideterm-settings/src/model.rs), and shared [settings types](../../crates/settings/oxideterm-settings-model/src/lib.rs) | Normalize and write through the store. The [Settings workspace and view](../../crates/settings/oxideterm-gpui-settings-view/src/entity.rs) own UI state; the [app bridge](../../crates/app/oxideterm-gpui-app/src/workspace/settings/surface_mount.rs) supplies host operations. |
| Saved profiles, topology, forwards, and Quick Commands | [Connection store](../../crates/connection/oxideterm-connections/src/store.rs), [topology](../../crates/connection/oxideterm-topology), [forwarding](../../crates/connection/oxideterm-forwarding), and [Quick Commands store](../../crates/terminal/oxideterm-quick-commands/src/store.rs) | Keep stable IDs and configuration independent of live transport and pane IDs. Write through the domain that owns the record. |
| Credentials and keys | [Native secret store](../../crates/security/oxideterm-secret-store/src/lib.rs) or [portable keystore](../../crates/app/oxideterm-portable-runtime/src/keystore.rs), through the domain adapter | Keep safe references in profile metadata; [secret values take a separate path](secrets-and-sensitive-data.md). |
| Browser display preferences and catalog | [Browser preferences](../../crates/app/oxideterm-gpui-web/src/preferences.rs) and [IndexedDB catalog adapter](../../crates/app/oxideterm-gpui-web/src/connections/storage.rs) | Origin-scoped storage; the catalog uses separate Demo and browser keys. Persist safe metadata, not live sessions, credentials, or device grants. |
| Window and session state | The owning feature or runtime entity | The [tab host](../../crates/ui/oxideterm-gpui-shell/src/tabs/model.rs) owns current scope and the last active tab per scope. [Remote-desktop viewer state](../../crates/desktop/oxideterm-gpui-remote-desktop/src/state.rs) owns stretch-to-fill, local cursor, and negotiated pointer state; they are not saved profile fields. |

Use `default_settings_path` and `data_directory_info` in the settings store to locate the active desktop directory. Portable mode, a custom path from `bootstrap.json`, and the platform default have different ownership and restart behavior. Setting a custom directory validates it and writes the bootstrap selection; it does not copy the contents of the old profile. Portable mode controls its own path.

## Change or diagnose desktop persistence

The store accepts a supported legacy flat shape and the current versioned envelope. It [normalizes](../../crates/settings/oxideterm-settings/src/normalize.rs) a valid input before writing the current envelope. Loading an unreadable or future envelope returns defaults with a warning and preserves the file; the instance blocks later saves. Use the CLI's [read-only settings loader](../../crates/app/oxideterm-cli/src/settings.rs) for inspection that must not rewrite or initialize a profile.

The settings store serializes updates and replaces files atomically. A general preferences write preserves discovery sources from the current file. Change a source through the targeted discovery update; [the discovery secret transaction](../../crates/settings/oxideterm-settings/src/store/discovery_secrets.rs) stages the new protected value, commits the reference, then retires the old value. Saving an earlier UI snapshot must not restore a deleted source or point to a missing secret.

When changing a field:

1. Identify the released files and supported external formats that carry it: settings envelope, section snapshot, archive, cloud replica, CLI JSON, or plugin payload. Change an unreleased representation directly.
2. Define the owner and semantics for missing, malformed, and older values. Update the model, normalization, owning store and affected consumers together. For appearance settings, fixed light, fixed dark, and system mode use the same per-scheme set of application and terminal theme choices.
3. Decide explicitly whether it belongs in [portable settings sections](../../crates/settings/oxideterm-settings/src/oxide_snapshot.rs). For example, a shell ID can travel but its executable override belongs to this device. Quick Command collection icons and colors belong to the portable collection. The command bar's selected collection is stored as [`quick_bar_category`](../../crates/settings/oxideterm-settings/src/model/terminal.rs), separately from filtering in the Quick Commands management view.
4. Use a synthetic temporary profile. Check the current format, any released input shape being migrated, and the relevant invalid input. Reload through the owning store and assert the effective value or the original bytes preserved after refusal. Exercise CLI or GPUI assembly when the change alters what those consumers do.

If a change seems to disappear, establish the active directory and profile first, then check write refusal and section membership. A browser preference, a desktop default, and a value omitted from portable sections have different fixes.

## Distinguish snapshots, archives, backups, and sync

| Format | What to preserve |
| --- | --- |
| Settings section JSON | Section selection, merge into current preferences, and redaction of device credential references. See [snapshot import/export](../../crates/settings/oxideterm-settings/src/oxide_snapshot.rs). |
| Encrypted `.oxide` archive | [Transfer](../../crates/connection/oxideterm-connections/src/oxide_file/transfer) owns archive selection, preview, inclusion of managed keys or other credentials, and skip/rename/replace behavior. An import changes local domain records and does not adopt a remote writer identity. |
| CLI backup | [CLI backup](../../crates/app/oxideterm-cli/src/backup.rs) owns its format and restore path; [the write guard](../../crates/app/oxideterm-cli/src/write_guard.rs) handles confirmation and pre-write backup for invasive commands. |
| Cloud Sync v3 | [Causal merge](cloud-sync-v3.md) applies through domain stores and tracks an encrypted baseline and replica. It uses stable record identities, not timestamps or runtime pane presence. |

When changing a user workflow, also verify the affected [cloud sync and backups](../user-guide/en/cloud-sync-and-backups.md) or [portable bundle](../user-guide/en/portable-oxide.md) behavior.

## Include business data in Cloud Sync

[ConfigurationView](../../crates/settings/oxideterm-cloud-sync/src/sync_v3/mapping.rs) captures and reconstructs portable fields. Only `values` participate in sync; `originals` hold local reconstruction data. Extend an existing resource for fields that share its identity and lifecycle.

1. Define the stable ID and merge unit. Connection display metadata and configuration already have separate groups; app settings merge by leaf. Strip device-local credential references, usage timestamps, and runtime IDs at the projection boundary.
2. Update collection, reconstruction, [`SyncScope` and item filters](../../crates/settings/oxideterm-cloud-sync/src/lib.rs), and `ConfigurationView::selected` together. Carry real dependencies such as a referenced Quick Command collection. An excluded record must not become a deletion.
3. Keep credentials and terminal environment variables behind their existing, separate opt-ins. Update the owning secret adapter for new credential kinds, never a plain settings field or conflict label.
4. Apply via the owning store and shared [coordinator](../../crates/settings/oxideterm-cloud-sync/src/operation/synchronize.rs). If adding another write boundary, extend the [recovery journal](../../crates/settings/oxideterm-cloud-sync/src/sync_v3/recovery.rs) with the corresponding checkpoint and rollback. Keep desktop, CLI, and Public MCP on the same coordinator.
5. Change the scope controls, preview labels, and [all 11 locale catalogs](i18n-and-product-copy.md) for any new visible category.

Extend the [mapping and replica tests](../../crates/settings/oxideterm-cloud-sync/src/sync_v3/tests.rs) for the changed behavior. Assert expected values for independent edits and competing changes, including the local value before resolution and the chosen value after. Where selection, live apply, or recovery changes, exercise one excluded record, an edit while preparing, or an interrupted store write as appropriate. Use the [focused verification route](verification.md) for the affected owner.
