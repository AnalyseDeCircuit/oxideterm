# Host Tools: Monitor, Multiplexers, Containers and Redis

[简体中文](zh-Hans/host-tools.md)

Host Tools operates on the selected local host or live SSH connection. A container daemon address is interpreted from that host, and Redis loopback means that host's loopback. Check the selected host before diagnosing availability or sending a mutation. The right host-tools rail ([`rail.rs`](../../crates/connection/oxideterm-gpui-host-tools/src/rail.rs)) organizes the 12 tools into Monitor / Operations / Tools groups with hover-pinning, true hiding, and custom grouping without changing tool ownership or backend subscriptions.

## Ownership and Capture

| Layer | Source | Owns |
| --- | --- | --- |
| Domain | [`oxideterm-connection-monitor`](../../crates/connection/oxideterm-connection-monitor/src/lib.rs) | Command construction, OS variants, parsing, probe results and capability-specific data |
| Feature | [`HostToolsEntity`](../../crates/connection/oxideterm-gpui-host-tools/src/entity.rs), [lifecycle](../../crates/connection/oxideterm-gpui-host-tools/src/lifecycle.rs), [delivery](../../crates/connection/oxideterm-gpui-host-tools/src/delivery.rs) | Host selection, panel state, dialogs, bounded requests/deliveries, cancellation and local refresh |
| Runtime bridge | [Capture contract](../../crates/connection/oxideterm-gpui-host-tools/src/bridge.rs), [desktop command targets](../../crates/connection/oxideterm-gpui-host-tools/src/exec.rs), [workspace mount](../../crates/app/oxideterm-gpui-app/src/workspace/root/init.rs) | Local child or connection-scoped SSH command capture; the workspace continues to own shared connection and window integration |

Use a host-bound capture with timeout and output limits. It runs generated commands in a local process or an [SSH command channel](ssh-command-channels.md), independent of the user's interactive shell. Large probes across containers, logs, packages, ports, and services use [bounded streaming runners](../../crates/connection/oxideterm-connection-monitor/src/bounded.rs) so stdout streams straight into the record reader while diagnostics and exit status stay capped. Cancel the capture when its owner retires; do not disconnect a shared node. Direct container terminals are a separate explicit action. Keep host identity on requests and reject results for a superseded host, instance or endpoint. For example, moving to another host clears the old container inventory and action dialogs and cancels its discovery probe.

## Host Monitor, Quick Monitor, and Shared Samples

- **Host Monitor and SSH Quick Monitor:** The redesigned [Host Monitor panel](../../crates/connection/oxideterm-gpui-host-tools/src/health/monitor.rs) renders flush hairline sections with architecture/RTT badges, CPU/RAM sparklines, per-core grids, dual-series network graphs, storage/GPU cards, and proportional process bars. The terminal bar embeds a per-host [Quick Monitor](../../crates/connection/oxideterm-gpui-host-tools/src/entity/quick_monitor.rs) bridged via [`host_tools_bridge.rs`](../../crates/app/oxideterm-gpui-app/src/workspace/connection_monitor/host_tools_bridge.rs) that shares the same connection-scoped sampler and interval settings.
- **Shared samples and virtualized panels:** `profiler_registry` shares live system samples across Host Tools panels and the [Topology graph](../../crates/connection/oxideterm-gpui-host-tools/src/topology/graph.rs) (which caches canvas layouts and culls offscreen cards and wires). Service inventories merge systemd/service units by ID with virtualized snapshots and logs in [`health/services.rs`](../../crates/connection/oxideterm-gpui-host-tools/src/health/services.rs) and [`health/logs.rs`](../../crates/connection/oxideterm-gpui-host-tools/src/health/logs.rs).

## Per-User `sudo` Multiplexer Switching (Tmux, Zellij, Herdr)

The [multiplexer panel](../../crates/connection/oxideterm-gpui-host-tools/src/multiplexer.rs) and [user-switch controller](../../crates/connection/oxideterm-gpui-host-tools/src/entity/mux_user.rs) allow inspecting and attaching to Tmux, Zellij, and Herdr sessions owned by another user via `sudo`, built on [`mux_user.rs`](../../crates/connection/oxideterm-connection-monitor/src/mux_user.rs):

- Usernames pass `validate_mux_sudo_user` (matching SFTP's `validate_sudo_user` boundary) before wrapping commands with `env LC_ALL=C sudo -n -H -u <user>` or `sudo -S` (`wrap_mux_sudo_command`).
- Non-interactive captures attempt passwordless/cached `sudo -n` first and re-validate saved credentials before falling back to an isolated per-user [sudo password dialog](../../crates/connection/oxideterm-gpui-host-tools/src/dialogs/sudo.rs). Passwords travel only through `capture_host_input` as a `Zeroizing` stdin payload (`mux_sudo_stdin_payload`), never via command-line arguments or a PTY; interactive terminal attach uses `wrap_mux_sudo_terminal_command` so `sudo` prompts directly on the user's PTY.
- Per-user sudo switching is scoped strictly to the Host Tools multiplexer panel; OxideSens / AI terminal and host tools remain bound to the SSH login account and never inherit the panel's elevated user selection.

## Container Engines, Instances and Actions

[`connection-monitor/src/container`](../../crates/connection/oxideterm-connection-monitor/src/container/mod.rs) separates CLI family (`ContainerEngine`), daemon route (`ContainerTransport`), and selected `ContainerInstance`. [Discovery](../../crates/connection/oxideterm-connection-monitor/src/container/discovery.rs) probes real CLI/daemon reachability on the selected host and keeps engine-specific failure details. [The panel](../../crates/connection/oxideterm-gpui-host-tools/src/health/container.rs) consumes the results for instance selection, inventory, stats and operation gating.

| CLI | Discovery and capabilities |
| --- | --- |
| Docker | Probes supported socket, TCP and CLI routes; offers Docker inventories and supported actions. |
| Podman | Probes its own socket, TCP and CLI routes. Pods and manual health-check actions are Podman capabilities. |
| `nerdctl` | Uses a real container listing to prove containerd is reachable; discovers the plain CLI and probes optional subcommands such as manifest inspection, disk usage, import and export. Do not infer support from Docker-like syntax or a printed client version. |
| WSL container CLI (`wslc`) | Discovered as a CLI instance. Uses its own formatting and verbs; no daemon socket/TCP switch, pods, registry-auth tab, or pause/unpause. |

Use [engine capabilities](../../crates/connection/oxideterm-connection-monitor/src/container/engine.rs) and the selected instance's discovery result when enabling actions. Keep quoting, flags and platform adaptations in the [command builders](../../crates/connection/oxideterm-connection-monitor/src/container/command.rs), inventory normalization in [snapshot parsing](../../crates/connection/oxideterm-connection-monitor/src/container/parse.rs), and interactive exec/log/transfer launches in the [terminal command builder](../../crates/connection/oxideterm-connection-monitor/src/container/terminal.rs). Container inventories render through a shared virtual list (`tauri_virtual_list`), and Kubernetes pod/namespace listings in [`oxideterm-docker/src/list.rs`](../../crates/connection/oxideterm-docker/src/list.rs) paginate API responses (`limit(256)` with `continue_` cursors) instead of fetching unbounded cluster dumps. Confirm destructive operations against the originating host and instance, keeping the exact requested scope (for example, dangling-only versus all unused images). Never reuse a confirmation from a previous instance.

If an engine is missing, distinguish CLI availability on the selected host from daemon reachability, context/permissions, and a missing optional action. A successful inventory fetch from one engine does not establish support for another.

### Background Sampling

The container list also consumes a connection-scoped `ContainerSamplingSnapshot` produced by the profiler's container sampler. It discovers engines with the same probe as the panel, captures only the container inventory per engine, and keeps failures per engine. The panel prefers the sampled instance and falls back to manual discovery when sampling is off. The refresh interval (5/15/30/60 seconds) is persisted as `host_tools.container_sampling_interval_secs`; changing it or the Container power state restarts sampling through `ResourceSamplingConfig`. When discovery finds no engine, the sampler records an unavailable snapshot, closes its shell and re-probes after five minutes or when the panel opens/refreshes; background throttling stretches the cadence threefold. A sampled engine is applied only when `(engine, instance.id())` matches the selected instance. Images, volumes, networks and pods still come from manual discovery/snapshot.

## Redis Endpoint and Data Boundaries

The [Redis domain module](../../crates/connection/oxideterm-connection-monitor/src/redis.rs) discovers the host's loopback Redis and running Redis-family containers in Docker or Podman; it does not use `nerdctl` or `wslc` for Redis discovery. A container publishing the default Redis port suppresses the duplicate loopback entry. Container-backed requests run `redis-cli` inside the container, so they do not require a published port. Windows host scripts use the [Bash bridge](../../crates/connection/oxideterm-connection-monitor/src/windows.rs). Check CLI/runner availability and the endpoint's authentication state separately.

The [Redis panel](../../crates/connection/oxideterm-gpui-host-tools/src/health/redis.rs) owns endpoint selection, the per-database tree, search, previews, and confirmed mutations. Search browses bounded `SCAN` results; it is not a complete server inventory. Keep key/value parsing separate from UI rows, preserve the bounds on collection reads, and keep value creation, replacement, TTL and deletion on the selected endpoint/database. Endpoint changes invalidate the cached key list and reset the in-memory password.

The password and key arguments use the zeroizing capture stdin payload, never command-line flags, rendered command text, audit details or shell history. Use the existing secret capture path and respect line framing (line fields reject line breaks and NUL); a separate body frame supports multiline values where the operation allows them. Present parsed status and safe errors, not raw capture output. Follow [Secrets and Sensitive Data](secrets-and-sensitive-data.md) if new credentials or result fields are involved.

## Verify the Boundary You Changed

Use [container discovery fixtures](../../crates/connection/oxideterm-connection-monitor/src/container/discovery.rs) for probe/transport changes and the Redis tests in [`redis.rs`](../../crates/connection/oxideterm-connection-monitor/src/redis.rs) for command framing, scan results or denied credentials. For panel changes, reproduce a host or instance switch while a snapshot is in flight and confirm the new panel never receives the stale result. For a platform-specific capture change, verify a local and an SSH target on the affected platform. Choose the single owning crate and focused filter using [Verification](verification.md).

Public MCP has its own [Host Tools adapter](../../crates/ai/oxideterm-public-mcp-host/src/host_tools.rs) for supported captures and operations. A command offered in the panel is not automatically part of the [Public MCP catalog or permission model](ai-agents.md#public-mcp-follow-a-call-from-the-wire-to-its-owner).
