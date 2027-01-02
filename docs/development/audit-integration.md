# Integrating audit and session recording

[简体中文](zh-Hans/audit-integration.md)

Record the operation where it executes, with the identity of its actual target and evidence for the outcome. The Notifications & Audit view reads those records; visibility of the page does not control collection. For the product workflow, see [Audit and session recordings](../user-guide/en/desktop.md#audit-and-session-recordings).

## Service and projection owners

| Owner | Responsibility |
| --- | --- |
| [Audit service](../../crates/security/oxideterm-audit/src/service.rs) | Provides the writer, reader, recording sink, and health state. [Store](../../crates/security/oxideterm-audit/src/store.rs) and [key handling](../../crates/security/oxideterm-audit/src/key.rs) own the encrypted local data boundary. |
| [Desktop audit feature](../../crates/security/oxideterm-gpui-audit/src/surface.rs) | `AuditState` retains the service, registration, and client and owns queries, settings and recording-page tasks. The workspace [starts](../../crates/app/oxideterm-gpui-app/src/workspace/root/init.rs) and [mounts](../../crates/app/oxideterm-gpui-app/src/workspace/audit.rs) it and bridges actions such as opening playback. Confirmations (`ClearAudit`, `EnableRecording`, `ExportDetails`) use an in-app scrollable `AuditConfirmDialog` (never OS `window.prompt()`), event metadata renders in a compact scrollable two-column detail grid ([`events.rs`](../../crates/security/oxideterm-gpui-audit/src/events.rs)), and Severity/Kind filters use keyboard-navigable overlay dropdowns (`select_overlay_popup` in [`filters.rs`](../../crates/security/oxideterm-gpui-audit/src/filters.rs)). |
| [CLI entry point](../../crates/app/oxideterm-cli/src/main.rs) | Owns its service and audit context for the command's lifetime. Execution code reuses the provided client or context rather than creating a writer per operation. |
| [Public MCP audit projection](../../crates/ai/oxideterm-public-mcp/src/audit.rs) | An independent, bounded, client-scoped projection of tool name, target digest, authorization and outcome. It does not provide access to encrypted application history or recordings. |

## Instrument an operation

Follow [SFTP file operations](../../crates/transfer/oxideterm-sftp/src/session/file_ops.rs) for a concrete example. `delete_recursive` starts an operation, relates child work to its operation ID, counts completed removals, and reports `Partial` if a later failure follows successful deletions.

1. Use the execution owner's [`AuditContext`](../../crates/security/oxideterm-audit/src/operation.rs) for the session, consumer, transport and target. Carry request provenance and parent identity through `for_request` or `with_request`. In a broadcast or cross-host copy, each destination retains its own identity; the source terminal supplies neither identity nor evidence for other targets.
2. Start before the side effect with `AuditOperation::in_request`, `in_context`, or the owner's operation method. Record approval where the decision occurs. A broker request and its child operations can have different outcomes; keep them related rather than logging two copies of the same result.
3. Finish with the strongest [evidence](../../crates/security/oxideterm-audit/src/model.rs) available. Use `result` for a completed protocol operation, `changed` for a true write versus `Unchanged`, or `finish` for an explicit outcome, evidence, exit code and byte count. `Sent` plus dispatch evidence means input left the client, not that a remote command succeeded. Dropping an unfinished operation records `Unknown`; cancellation should state what actually stopped.
4. Reuse a stable action ID for the same operation. For a new one, add `event_log.actions.<id>` to `eventLog.json` in [all 16 locale catalogs](../../crates/foundation/oxideterm-i18n/locales/) (including required CLDR plural keys where counts apply) and run the [i18n audit](i18n-and-product-copy.md). Stored records keep the raw ID.

### Carry provenance across task boundaries

`AuditContext::scope` follows the future being polled. A separately spawned task does not inherit it; capture and apply the context inside the spawned work. Use `scope_optional` when no context is available and `with_sync_request` only for the synchronous handler lifetime. See [scope implementation and tests](../../crates/security/oxideterm-audit/src/scope.rs).

## Keep recordings at the output boundary

Operation collection and automatic output recording are off initially. Recording requires audit collection enabled and explicit recording consent. Reuse `RecordingSink` at the owning terminal's output path; a rendered pane is not a complete or correctly ordered source of bytes.

On SSH, [`ssh_parser.rs`](../../crates/terminal/oxideterm-terminal/src/session/ssh_parser.rs) consumes protocol data before [the recording output path](../../crates/terminal/oxideterm-terminal/src/recording_output.rs) receives display output. Preserve private-control filtering, ordered draining under recording backpressure, and close or interruption behavior. Automatic recording captures displayed output and terminal sizing, not raw keystrokes; echoed secrets can still appear. These recordings remain encrypted on the device and outside cloud sync. A manually saved `.cast` is a separate plaintext recording.

Use [redaction](../../crates/security/oxideterm-audit/src/redact.rs) and protected detail APIs for operational text such as a path or command. Never add credentials, raw tool inputs, clipboard contents, or remote desktop frames to audit details. [JSON/CSV export](../../crates/security/oxideterm-audit/src/export.rs) writes audit records in plaintext; protected fields are included only through the separately confirmed protected-details path (which renders a bounded, `Zeroizing` 1,000-character redacted preview inside `AuditConfirmDialog` before writing), not the summary export. When workspace Privacy Mode is enabled, the desktop Audit and Notifications views additionally mask displayed targets, endpoints, and detail payloads via [`privacy.rs`](../../crates/ui/oxideterm-gpui-ui/src/privacy.rs) (`mask_if_privacy_endpoint`, `mask_if_privacy_text`, `redact_sensitive_text`) across [events](../../crates/security/oxideterm-gpui-audit/src/events.rs), [sessions](../../crates/security/oxideterm-gpui-audit/src/sessions.rs), and [recordings](../../crates/security/oxideterm-gpui-audit/src/recordings.rs).

## Diagnose and verify

| Symptom | Check first |
| --- | --- |
| No record for an operation | Check policy, service health and query filters, then check whether the producer started a record on the correct scoped context. |
| Record has the wrong origin, target, or result | Check request propagation, destination context and the completion call; compare its evidence with the actual side effect. |
| Recording is missing or incomplete | Check the recording switch, protected-store availability, and [recording service health](../../crates/security/oxideterm-audit/src/service/health.rs). Compare accepted output and completion status at the sink, not the size of the pane's scrollback. |

Use synthetic identities and a temporary store with the test key provider. In the affected producer, assert the real operation's action, target, provenance, parent link, outcome, and evidence. Exercise partial success when earlier effects can survive a later failure. For a recording change, extend the relevant [service tests](../../crates/security/oxideterm-audit/tests/recording_service.rs) for disabled policy, accepted bytes, storage errors, or completion. For desktop controls, test the changed filter, export confirmation, or playback interaction and use the affected single-crate route in [Verification](verification.md).
