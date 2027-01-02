# SSH command channels

[简体中文](zh-Hans/ssh-command-channels.md)

**Each physical SSH connection shares capability results. Each caller owns its execution channel.** OxideTerm builds on `russh 0.67.1` and `ssh-key 0.7.0`. Route remote work through `SshConnectionHandle` or the owning feature's adapter. The caller sets authorization, cancellation, timeouts and output limits. Let `oxideterm-ssh` select the channel, run login actions and verify readiness. Avoid running a separate probe or fallback loop in a feature.

## Choose an entry point

| Workload | Entry point and lifetime |
| --- | --- |
| OS detection | [`ensure_remote_env`](../../crates/connection/oxideterm-ssh/src/connection_registry.rs) coalesces concurrent requests. Detection uses the selected channel directly to avoid recursing into an executor that needs the OS type. |
| One-shot command | [`execute_command`](../../crates/connection/oxideterm-ssh/src/transport/command.rs) returns the channel kind, output, exit status and truncation flag. Check `stderr_merged` because a PTY combines stderr and stdout. |
| Read-only Host Tools query | The [command target](../../crates/connection/oxideterm-gpui-host-tools/src/exec.rs) routes captures through `capture_snapshot_observed`. Each tool instance serializes access to its own [`SshSnapshotShell`](../../crates/connection/oxideterm-ssh/src/transport/command/snapshot.rs). Return a shell for reuse only after reading the entire response frame. Large remote inventories (containers, logs, packages, ports, and services) use [bounded streaming probes](../../crates/connection/oxideterm-connection-monitor/src/bounded.rs) so stdout streams straight into the record reader while diagnostics and exit status stay capped. |
| Continuous sampling and remote port scans | [Resource sampling](../../crates/connection/oxideterm-ssh/src/monitor.rs) and [forwarding scans](../../crates/connection/oxideterm-forwarding/src/profiler.rs) each own the sampler returned by `ResourceSampler::open_shell` until their task ends. |
| Sensitive input | Use a private channel through [`capture_host_input`](../../crates/connection/oxideterm-ssh/src/transport/controlled_input.rs). Send the payload on stdin only after the handshake succeeds. Keep secrets out of command strings and close the channel after use. |
| Standalone SSH IDE | [`bind_node`](../../crates/editor/oxideterm-ide-fs/src/agent/binding.rs) requests an exclusive bidirectional stream through [`IdeChannel::open`](../../crates/editor/oxideterm-ide-fs/src/agent/channel.rs). The first use negotiates the stream separately. The result affects only the IDE's SSH option. |
| Open an independent IDE from a terminal's current directory | The [directory picker](../../crates/app/oxideterm-gpui-app/src/workspace/terminal_cwd.rs) supplies the path. Reuse the bound IDE tab or ask the user to select a file access method. |
| Convert a terminal to an IDE | [`from_shell_channel`](../../crates/editor/oxideterm-ide-fs/src/agent/binding.rs) uses the existing PTY, verifies its shell directly and returns it to the terminal on exit. This path works independently of command channel discovery. |

## Channel selection and readiness

On a shared connection the [registry](../../crates/connection/oxideterm-ssh/src/connection_registry.rs) starts asynchronous environment detection after the first visible terminal starts, preserving the first login for the user. If no terminal is queued or being restored, the connection runtime starts discovery when the target node is ready. Disabling automatic environment detection disables channel discovery, OS identification and automatic shell integration. IDE pickers, host tools, port scans and commands only consume the connection’s results.

[`initial_channel`](../../crates/connection/oxideterm-ssh/src/transport/command/selection.rs) coalesces concurrent requests into one discovery per physical connection. It tries Exec, a shell without a PTY, then a shell with a PTY, stopping at the first success. Enabling login actions excludes Exec.

- The Exec probe requires exit code 0 and untruncated output containing a random marker on its own line.
- Each [new shell](../../crates/connection/oxideterm-ssh/src/transport/connection.rs) runs its own ordered [login actions](../../crates/connection/oxideterm-ssh/src/login.rs) (up to 32 Expect/Send steps). `ShellLogin::pool_suffix` scopes channel-selection sharing to one SSH transport and identical login-action configuration. Background sessions can send text, templates, and Enter; a credential prompt requiring confirmation or invalid configuration stops fallback. Steps may match and reuse captures from previous output via [`PreviousMatch` and `OutputHistory`](../../crates/terminal/oxideterm-terminal-triggers/src/previous.rs): SSH login previous-output matching enables opt-in bounded `fancy-regex` lookaround and backreferences through [`oxideterm-user-regex`](../../crates/foundation/oxideterm-user-regex/src/lib.rs) (linear-first with strict backtrack, input, and resource limits), whereas live terminal prompt, trigger, TOTP, and highlight matchers remain strictly linear-time.
- Each new shell [waits for the last line to settle](../../crates/connection/oxideterm-ssh/src/transport/readiness.rs) after login actions. Without actions, it checks queued output and verifies a silent shell immediately. Each retry uses a fresh marker. Only the latest reply can release the channel to the caller.

## Transport authentication, proxies, and credential binding

- **OpenSSH identity and agent policy:** [`transport/identities.rs`](../../crates/connection/oxideterm-ssh/src/transport/identities.rs) honors OpenSSH `IdentityFile`, `IdentitiesOnly`, and agent-selection policies across imports and jump hops. Saved primary-key passphrases apply only to the primary key and never leak onto secondary `IdentityFile` entries; public-key probing stops immediately when the server disallows further publickey attempts.
- **Upstream proxies and TCP keepalive:** [`upstream_proxy.rs`](../../crates/connection/oxideterm-ssh/src/upstream_proxy.rs) enables OS TCP keepalive on dialed SSH sockets and delegates SOCKS5 and HTTP `CONNECT` tunneling to [`oxideterm-network-proxy`](../../crates/connection/oxideterm-network-proxy/src/tcp/mod.rs), which accumulates fragmented/chunked `CONNECT` response headers safely up to `HTTP_CONNECT_MAX_HEADER_BYTES` (16 KiB) before validating the status line.
- **Transport-attempt-bound credential persistence:** [`runtime/transport.rs`](../../crates/connection/oxideterm-gpui-ssh-runtime/src/runtime/transport.rs) binds authentication outcomes to the active transport attempt through `AuthReceipt`. Because a successful login can bypass or replace configured credentials, credential persistence runs only after the matching attempt is confirmed, preventing stale or superseded attempts from overwriting saved secrets.

## Lifetime and feature availability

`PooledSshConnection.commands` stores the discovery result, including failures and timeouts. Nodes sharing a physical connection share that result. Refreshing a page, switching tools, expiring idle shells and command failures leave it intact. Only a new physical connection starts fresh discovery. If OS detection fails on an available channel, Host Tools and the forwarding page can explicitly call `retry_remote_env_detection()` to retry OS detection with the selected method.

- On **shared connections**, enable authorized Host Tools power controls and the [IDE's SSH option](../../crates/editor/oxideterm-gpui-ide/src/workspace/access.rs) only when `command_channel_state()` is `Available`. The IDE also checks `command_stream_failures()`. Terminal access, SFTP and manual forwarding remain independent of command channel availability.
- Under the **single-channel policy**, [`for_channel_strategy`](../../crates/connection/oxideterm-connections/src/store/types.rs) disables standalone IDE access, Host Tools and port forwarding while preserving user preferences. Terminals and SFTP use separate connections without background command discovery.

Channel discovery notifies the IDE immediately. Host tools and port scans wait for successful OS identification before sampling.

## Execution failures and diagnostics

Ordinary commands use the selected method directly and return failures to the caller. A lost response after possible submission yields `CommandOutcomeUnknown`. Never replay a write or service restart automatically. Continuous read-only sampling prefers a shell and can try an alternative within the sample's original deadline. Sampling and IDE stream negotiation both skip methods that failed during discovery.

[Startup diagnostics](../../crates/connection/oxideterm-ssh/src/connection_registry/probe.rs) record attempted methods, failure stage, reason and the last meaningful redacted line. Preserve prompts without a trailing newline. Exclude credentials, login replies and application output.

## Regression checks

For selection or reuse changes, use the [mock SSH server](../../crates/connection/oxideterm-ssh/src/transport/command/tests.rs) to check probe counts, caller isolation and command submission counts. For IDE changes, also check [single-channel restrictions, stream negotiation and terminal restoration](../../crates/editor/oxideterm-ide-fs/src/agent/channel_tests.rs). Choose focused tests using the [verification matrix](verification.md).
