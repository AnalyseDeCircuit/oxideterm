# Secrets and sensitive data

[简体中文](zh-Hans/secrets-and-sensitive-data.md)

Follow the value, not the field name. Passwords, private keys, passphrases, MFA responses, tokens, cookies, and authentication headers are secret. A URI, command, environment variable, clipboard payload, terminal excerpt, or settings fragment can carry the same value.

## Follow the secret through its owner

For each path, identify who owns the value now, which consumer is allowed to use it, and when that owner clears its last copy. Use `Zeroizing<T>`, `Zeroize`, or an equivalent drop guard for owned buffers. Expose borrowed data only at the consumer boundary. If a downstream API needs a copy, bound and zeroize that copy too. Provide a redacted `Debug` implementation rather than deriving it for a type that can expose the value.

| Boundary | Where to start | Preserve |
| --- | --- | --- |
| Form or interactive prompt | [`SecretString`](../../crates/connection/oxideterm-connections/src/secret.rs) and [SSH transport authentication](../../crates/connection/oxideterm-ssh/src/transport/auth.rs) | Convert UI-owned input at handoff. Clear the old draft after successful handoff, cancellation, replacement, or teardown. Keyboard-interactive answers and MFA fallbacks have the same lifetime rules as passwords. |
| Launch or spawned task | [Shared launch parser](../../crates/connection/oxideterm-ssh-launch/src/lib.rs) and [CLI URI adapter](../../crates/app/oxideterm-cli/src/uri.rs) | Honor explicitly supplied credentials in supported URIs for that connection. The CLI keeps the URI in a zeroizing buffer and redacts its debug output. Do not echo a URI with credentials or retain it in app history. Move only the needed secret into async work and tie the task to the runtime owner. |
| CLI credential setter | [`secrets` arguments](../../crates/app/oxideterm-cli/src/args/secrets.rs) and [cloud sync secret entry](../../crates/app/oxideterm-cli/src/cloud_sync_secrets.rs) | For dedicated setters, pass the value through stdin or an explicitly supported environment variable; use its variable name, not its value, in argv. Keep argv boundaries when launching subprocesses and never fall back to executing interpolated text via a shell. |
| Stored credential | [NativeSecretStore](../../crates/security/oxideterm-secret-store/src/lib.rs) or [portable keystore](../../crates/app/oxideterm-portable-runtime/src/keystore.rs) via the domain owner | Leave protected values in the designated store. Persist stable account references and safe configuration in ordinary JSON; stage new references before retiring the old secrets. Distinguish an absent slot from an unavailable or locked store. |
| Workspace lock | [`AppLockStore`](../../crates/security/oxideterm-app-lock/src/lib.rs) | Store the Argon2id verifier in the native secret store or portable keystore. Check configuration via metadata so opening settings does not prompt for store access. |
| SSH security-key signing | [FIDO provider client and protocol](../../crates/security/oxideterm-security-key/src/lib.rs) | Keep PINs and key handles in zeroizing buffers on the private signing path and out of diagnostics. |
| Export or synchronization | [Archive transfer](../../crates/connection/oxideterm-connections/src/oxide_file/transfer) and [Cloud Sync v3](cloud-sync-v3.md#what-merges) | Cross the encrypted boundary only for the material selected. Managed keys, passphrases, and portable credentials have explicit inclusion rules. Archive, cloud, and portable-keystore passwords have separate owners. |

On macOS, only owners with a need to preserve legacy text or multiline values should choose the corresponding native read API. Follow the owner's authentication and migration path rather than retrying a denied read via another backend.

## Redact at each output boundary

Log the operation, safe identity, and outcome. Never log the token, secret-bearing URI, derived command, header, prompt answer, or raw terminal text. Redact before constructing the outgoing payload: an AI tool result, exported audit record, support bundle, and tracing event each has its own output boundary. Use the safe summaries in the CLI [report collector](../../crates/app/oxideterm-cli/src/report.rs) and the protected recording policy in [Audit integration](audit-integration.md) as starting points; avoid formatting whole request objects or treating an encrypted recording as free of secrets.

## Public MCP credentials

There are two separate credential classes:

| Class | Owner | Public result |
| --- | --- | --- |
| MCP client bearer token | [Client registry](../../crates/ai/oxideterm-public-mcp/src/auth.rs) | Cleartext returned on creation or rotation; registry stores the digest and access configuration. |
| Saved connection credential | [Connection adapter](../../crates/ai/oxideterm-public-mcp-host/src/connections.rs) and the owning domain store | Authorized requests can check slot status, set a value, or forget it. Tool responses report metadata and operation result, not the credential. |

Treat grant changes, audit projections, and frame or clipboard results as distinct controls. A grant that permits a tool to use or set a credential does not authorize disclosing it in an ordinary tool envelope.

## Verify the actual boundary

Use a distinctive synthetic value in the actual credential input. Check the changed output or serialized record for the expected safe metadata and absence of that value. For authentication lifetime changes, exercise the failure, cancellation, or timeout that releases the owner rather than assuming the happy-path cleanup covers them. For a storage change, distinguish a blocked native read from a missing secret and verify pre-commit and post-commit behavior where the change can leave an orphan or stale reference.

Use the [secret-handling review guidance](../../.agents/skills/oxideterm-secret-zeroize/SKILL.md) for code changes and the [portable bundle guide](../user-guide/en/portable-oxide.md) for the user-facing inclusion contract.
