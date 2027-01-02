# Cloud Sync v3

[简体中文](zh-Hans/cloud-sync-v3.md)

The domain stores own the configuration in use; the sync replica records what changed and which versions disagree. Start in [the shared coordinator](../../crates/settings/oxideterm-cloud-sync/src/operation/synchronize.rs) when merge, recovery, or publication is wrong. Start in the caller when the wrong scope, direction, or approval reached it. See [Cloud Sync and Backups](../user-guide/en/cloud-sync-and-backups.md) for the user workflow.

## Owners and entry points

| Boundary | Code to read |
| --- | --- |
| Desktop preview, conflict selection, and operation lifecycle | [Panel surface](../../crates/settings/oxideterm-gpui-cloud-sync/src/panel/surface.rs), [causal panel](../../crates/settings/oxideterm-gpui-cloud-sync/src/panel/causal.rs), [shared sync widgets](../../crates/settings/oxideterm-gpui-settings-view/src/cloud_sync.rs), and [causal runtime](../../crates/settings/oxideterm-gpui-cloud-sync/src/runtime/causal.rs); the app [mounts the feature](../../crates/app/oxideterm-gpui-app/src/workspace/cloud_sync/surface.rs) and supplies the live stores. The surface adapts to both Classic and Modern (OxideSens) shell chrome via `tokens.is_modern_shell()`. |
| CLI command and configuration ownership | [cloud_sync_write.rs](../../crates/app/oxideterm-cli/src/cloud_sync_write.rs) takes the desktop channel locks and, in portable mode, the bundle lock for the operation. [Cached preview and diff](../../crates/app/oxideterm-cli/src/cloud_sync_preview.rs) answer a different question from a fresh remote prepare. |
| Public MCP | [sync_protocol.rs](../../crates/ai/oxideterm-public-mcp-host/src/sync_protocol.rs) prepares plans and applies them on the desktop owner. [Plan and undo handles](../../crates/ai/oxideterm-public-mcp-host/src/sync_handles.rs) are bounded and expire. Apply checks the current settings and configuration; undo is available only where the checkpoint covers the affected scope. |
| Shared mapping, merge, and state | [ConfigurationView](../../crates/settings/oxideterm-cloud-sync/src/sync_v3/mapping.rs), [SyncReplica](../../crates/settings/oxideterm-cloud-sync/src/sync_v3/replica.rs), and [ReplicaStore](../../crates/settings/oxideterm-cloud-sync/src/sync_v3/storage.rs). |

The CLI's `cloud-sync sync`, `push`, `pull`, and remote `apply --strategy merge` all call causal **merge**. Without `--yes` they prepare a remote preview without committing domain data or publishing. Replace, rename, and skip are archive strategies, not alternatives to v3 merge. `resolve --strategy local-wins` selects local candidates; use the desktop preview to select individual remote candidates.

Desktop **Download** applies remote values in scope without a remote write and refuses to apply unresolved download conflicts. **Merge** combines causal changes. **Upload** publishes selected local values as the chosen state after comparing with remote history. These are different plans, not different provider protocols.

## What merges

The encrypted local replica persists the effective baseline last applied to the domain stores. Capture local edits against that baseline, not whichever candidate Automerge happens to display first. Independent edits merge; on conflict, the existing local value remains in use until explicit resolution. A new, conflicted record stays unmaterialized if there is no complete local record. Excluding a resource does not write a deletion.

Mappings cover saved SSH connections, local terminals, serial, Telnet, Mosh, BLE, plugin connections, containers, standalone SFTP and FTP, remote desktops, forwarding rules, Quick Commands and collections, TOTP metadata, application settings, and plugin settings. Display metadata merges independently from connection configuration; application settings merge by leaf through the section allowlist in [`oxide_snapshot.rs`](../../crates/settings/oxideterm-settings/src/oxide_snapshot.rs) (`general`, `terminalAppearance`, `terminalBehavior`, `appearance`, `connections`, `network`, `fileAndEditor`, `ai`, `localTerminal`, `nativePreferences`).

Device-local state intentionally stays out of sync publications:

- **Native credential references and runtime usage metadata** (`updatedAt`, `lastUsedAt`, keychain handles) do not travel. Credential values and `localTerminal.customEnvVars` have separate opt-ins, including for application on the receiving device.
- **Ordered SSH login actions** (`options.login_actions`) remain strictly local to the device; [`store/sync.rs`](../../crates/connection/oxideterm-connections/src/store/sync.rs) strips them on export and preserves the local device's steps when merging remote connection updates.
- **Startup workspace layout metadata** ([`workspaces/last_layout.json`](../../crates/foundation/oxideterm-workspace/src/layout_persistence.rs)) is device-local and never enters `ConfigurationView`.
- **Local shell path overrides and per-device UI state**: `localTerminal.shellPaths` ([`oxide_snapshot.rs`](../../crates/settings/oxideterm-settings/src/oxide_snapshot.rs)), per-device host-tool executable overrides ([`model/misc.rs`](../../crates/settings/oxideterm-settings/src/model/misc.rs)), `windowUI` split states, and local `sidebarUI` geometry/manual-order fields (`catalog_manual_order`, `catalog_group_manual_order`, `session_manual_order` in [`model/ui_connection.rs`](../../crates/settings/oxideterm-settings/src/model/ui_connection.rs)) remain local; under `connections`, `oxide_snapshot.rs` allowlists only `sidebarUI.closedSessionRetentionSecs`.

Automerge stores references to value objects. Authorized credential values can be present in those objects and are encrypted with the replica and published snapshot; they are not safe to log or put in preview labels. The [profile](../../crates/settings/oxideterm-cloud-sync/src/credentials.rs) and [auxiliary](../../crates/settings/oxideterm-cloud-sync/src/sync_v3/auxiliary_secrets.rs) adapters handle managed SSH keys, primary and hop passwords, passphrases, proxy and privilege credentials, AI keys, and plugin keys. Plugin secret accounts become discoverable through the plugin owner's read/check/write/delete path; native storage is not an inventory of arbitrary historical accounts. For a new resource, follow [the mapping workflow](settings-data-and-migrations.md#include-business-data-in-cloud-sync).

## Apply, recover, and publish

1. **Prepare.** Read the local stores, enumerate each writer's latest publication, and build a preview without applying domain writes or publishing. Keep the plan and its operation permit together.
2. **Apply.** Re-read the live stores after the network phase to keep intervening edits concurrent. Validate the desired state, including referenced owners, then write an encrypted [recovery journal](../../crates/settings/oxideterm-cloud-sync/src/sync_v3/recovery.rs) before changing multiple stores. Record new protected slots before creating them; defer deletion of obsolete slots until commit. Commit domain data, the effective baseline, and the replica on the configuration owner.
3. **Publish.** Reserve the sequence and persist the exact encrypted bytes before the network write. A lost response retries the same path and ciphertext. [Provider publication](../../crates/settings/oxideterm-cloud-sync/src/backend/publications.rs) reads the bytes back before acknowledging the write. Edits made during upload remain dirty because the baseline is captured at application.

V3 objects use `sync-v3/<writer>/<sequence>-<digest>.oxide`. Once a replica's history contains a reusable SSH login credential, its material, or a profile referring to it, it publishes schema 4 with the suffix `.oxide-v4`. Both formats share writer identities and sequence numbers. V3 clients enumerate only `.oxide` objects. New clients enumerate both suffixes, verify the encrypted schema against the filename, and merge the latest snapshot per writer. All providers, including HTTP JSON servers, must list both suffixes under the existing prefix. Cleanup keeps the writer's newest five objects, all objects acknowledged within the last 24 hours, and its last V3 object.

An unfinished journal restores the prior domain state and protected-account inventory, including removal of slots created by the failed operation. A committed journal resumes cleanup rather than undoing the applied changes. Desktop [startup](../../crates/app/oxideterm-gpui-app/src/workspace/root/init.rs) recovers before mounting consumers; running desktop sync recovers on the live owner, using its forwarding registry and refreshing consumers. Pending recovery blocks other CLI configuration writes through the [write guard](../../crates/app/oxideterm-cli/src/write_guard.rs); read-only and portable-unlock operations stay available. Reopen the desktop or use a confirmed CLI sync with the desktop closed; keep the journal and the protected store intact.

## Providers and HTTP JSON

WebDAV, S3, Dropbox, OneDrive, Google Drive, Gist, Git, and HTTP JSON implement the same publication lifecycle. Flat providers encode the namespace in object names. First-time Gist creation requires confirmation; the private Gist ID is persisted before upload so retries reuse the destination.

- `GET /v1/namespaces/{namespace}/objects?prefix=sync-v3/&cursor={cursor}` returns `{"objects":[{"path":"sync-v3/<writer>/<sequence>-<digest>.oxide"}],"nextCursor":null}`. Omit `cursor` initially and follow every nonempty `nextCursor`.
- A new namespace returns an empty `objects` array. A 404, 405, or 501 on listing means the server needs the listing API; it does not mean an empty sync space.
- `GET /v1/namespaces/{namespace}/objects/{path}` returns exact bytes or 404. `PUT` stores the object; the client reads it back before acknowledging publication.
- `DELETE` at the same path removes a superseded object. Successful responses and 404 are idempotent success.

Listings must cover all matching objects. Cursors are opaque and must advance. Malformed identities and repeated cursors are errors. If the client reports `sync_protocol_upgrade_required`, inspect the [listing and deletion adapter](../../crates/settings/oxideterm-cloud-sync/src/backend/http_json/publications.rs) and deploy a server with both endpoints; successful individual object reads and writes do not establish v3 support.

## Archives, upgrade, and password changes

The [version 2 container](../../crates/connection/oxideterm-connections/src/oxide_file/container.rs) authenticates the header, salt and nonce and encrypts the document purpose and metadata with the payload. Archives and sync publications use password-derived keys; local replicas and recovery journals use a separate protected local key. Released version 1 archives remain readable. An archive restore creates local changes; it does not restore replica identity or publication history. Legacy cloud objects can be converted to causal snapshots without deleting the old objects; only selected resources are applied locally.

Embedded SSH certificate/private-key pairs are restored through managed authentication and staged secret recovery. Reuse requires both matching fingerprint and certificate; passphrases are preserved. An incomplete pair is rejected before application.

The [password change operation](../../crates/settings/oxideterm-cloud-sync/src/operation/synchronize/password_change.rs) creates a fresh namespace, publishes and verifies its snapshot, then activates the new configuration. Failed upload or activation leaves the previous destination usable; rotation retains the old snapshots and password. Other devices join the new namespace with the new password. CLI `cloud-sync change-password --yes` reads the new password from stdin. Local-file archives have their own password.

## Diagnose and verify the affected boundary

| Symptom | Check first | Regression evidence |
| --- | --- | --- |
| A field is missing or picked the wrong value | The selected resource set, effective baseline, and leaf or group mapped by `ConfigurationView`. | Independent edits, concurrent edit/delete, and excluded resources in [replica and mapping tests](../../crates/settings/oxideterm-cloud-sync/src/sync_v3/tests.rs). |
| Local data applied but upload remains pending | The staged path and bytes, provider readback, and `publication_pending` / `cleanup_pending` in the result. | Retry after a lost response uses identical bytes; readback corruption does not acknowledge publication. See [coordinator tests](../../crates/settings/oxideterm-cloud-sync/src/operation/synchronize.rs) and [provider fixtures](../../crates/settings/oxideterm-cloud-sync/src/backend.rs). |
| Stores disagree after an interruption | Whether the journal was committed and whether the same owner and protected-store profile are open. | Inject a failure between real store mutations and check recovery of both data and protected slots. |
| Rotation failed | Whether the new snapshot was verified and which configuration was activated. | The old namespace remains usable when upload or activation fails. |

Use synthetic records, temporary encrypted stores, and the affected single-crate check in [Verification](verification.md). Report native keychain or live-provider checks separately from fixture results.
