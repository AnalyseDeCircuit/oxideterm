# Debugging And Reproduction

[简体中文](zh-Hans/debugging.md)

Begin with a fresh reproduction and the layer that first disagrees with expectations. A parser error, a stale session binding and a GPU presentation failure can look alike on screen; collect the inputs and observations that separate them before changing code.

## Capture The Reproduction

Record the version/commit and installed or source-built binary, OS/architecture, active settings context, minimal steps, expected result and actual result. For a native window issue add the renderer profile, display scale, window mode and exact focus/input sequence. For a connection issue add protocol, server family, authentication mode and whether the route is direct, proxied or through a jump host. Use synthetic input and omit actual hostnames, usernames, command history and credentials from shared evidence.

For configuration symptoms, start with the CLI companion (`oxideterm`, not the desktop binary `oxideterm-native`):

```sh
oxideterm paths --json
oxideterm diagnose --json
oxideterm --config-dir ./fixture-config doctor --strict
```

[`paths`](../../crates/app/oxideterm-cli/src/paths.rs) shows the effective CLI files. [`diagnose`](../../crates/app/oxideterm-cli/src/diagnose.rs) checks file presence/readability, settings/connection/cloud-sync loading and SSH capability. [`doctor`](../../crates/app/oxideterm-cli/src/doctor.rs) classifies health checks; `--strict` treats warnings as failures. A fixture directory isolates these checks. GUI-routed commands use the app's active profile; [local development](local-development.md) explains the distinction.

## Collect The Right Logs

Open **Settings → Help → Diagnostics → Log Directory** to find the active desktop log. [The logging code](../../crates/app/oxideterm-gpui-app/src/logging.rs) redacts log lines, span fields, and flight-recorder entries before enqueueing them onto the bounded async writer (dropping oversized lines safely instead of splitting across a secret), writes `logs/oxideterm-native.log` beside the active `settings.json`, caps it at 10 MiB and compacts older lines. Rust panics also produce a separate `oxideterm-native-crash.log` with a redacted panic payload and backtrace, capped at 2 MiB.

Use **Debug Logging** in the same panel for the smallest reproduction and turn it off afterward. [Runtime settings](../../crates/app/oxideterm-gpui-app/src/workspace/root/runtime_settings.rs) reload the filter in the running native app. If a valid `RUST_LOG` set the filter at launch, it takes precedence over the UI toggle. For a source-built binary, enable only the targets needed and reuse the same executable between attempts:

```sh
RUST_LOG=warn,oxideterm_gpui_app=debug,oxideterm_ssh=debug target/debug/oxideterm-native
```

To share validation summaries instead of an entire data directory, use [the CLI report bundle](../../crates/app/oxideterm-cli/src/report.rs):

```sh
oxideterm report --bundle ./oxideterm-report.json --json
```

The bundle contains settings, connection, cloud-sync and doctor summaries, not the desktop log or a copy of the settings directory. Review its paths, labels, sync hints and error text before sharing. Attach only the relevant redacted log range or screenshot separately; [sensitive-data guidance](secrets-and-sensitive-data.md) applies to both.

## Route A Symptom To Its Owner

| Symptom | First comparison and source route |
| --- | --- |
| SSH node goes offline when closing a tab, or a forward stops after reconnect | Compare the Connection Monitor event to the logical node, transport generation and remaining consumers. Follow the [ownership guide](runtime-ownership.md) and [connection registry](../../crates/connection/oxideterm-ssh/src/connection_registry.rs) rather than using the presence of a terminal as proof of connectivity. |
| IDE file listing, save or transfer hits the wrong target | Record the selected root and backend (local, SFTP, or agent), and whether the root or tab changed before delivery. Start at [the IDE file jobs](../../crates/editor/oxideterm-gpui-ide/src/surface/file_jobs.rs) and [filesystem implementations](../../crates/editor/oxideterm-ide-fs/src/). |
| Container or Redis operation reaches the wrong host | Record the selected local host or SSH node, then the container engine and daemon route or Redis endpoint. `wslc` is an engine choice, not a switch to an arbitrary WSL distribution. See [host tools](host-tools.md). |
| Plugin missing, installed but not loaded, or incompatible | Separate source catalog discovery and compatibility from installed-package startup and host capability errors. Start with [plugin discovery](../../crates/plugin/oxideterm-gpui-plugins/src/plugin_entity/discovery.rs) and [plugin lifecycle](../../crates/app/oxideterm-gpui-app/src/workspace/plugin_lifecycle/mod.rs). |
| Public MCP pairing, reference or permission failure | Compare the paired client with the requested tool, target reference and approval status. Follow [Public MCP host endpoint state](../../crates/ai/oxideterm-public-mcp-host/src/endpoint.rs) and [AI and Public MCP boundaries](ai-agents.md); do not attach raw session secrets or terminal output. |
| AI MCP server timeout or stdio process drop | Inspect the per-server `request_timeout_secs` (`5–300s`, default `30s`) in [MCP server config](../../crates/ai/oxideterm-ai/src/mcp/model.rs), request dispatch in [protocol handling](../../crates/ai/oxideterm-ai/src/mcp/registry_protocol.rs), and process supervision in [stdio process lifecycle](../../crates/ai/oxideterm-ai/src/mcp/process.rs). A single-request timeout should leave a healthy stdio server alive; teardown indicates pipe EOF, framing mismatch, or process exit rather than a normal request timeout. |
| Privacy mode, screen-capture protection, or redaction mismatch | Separate OS window exclusion ([`screen_capture.rs`](../../crates/ui/oxideterm-gpui-platform/src/screen_capture.rs), returning `Supported` or `Unsupported` by platform), Privacy Curtain overlay state ([`workspace/root/render.rs`](../../crates/app/oxideterm-gpui-app/src/workspace/root/render.rs)), and render-layer redaction/masking ([`privacy.rs`](../../crates/ui/oxideterm-gpui-ui/src/privacy.rs) and [terminal rows](../../crates/terminal/oxideterm-gpui-terminal-view/src/element/rows.rs)). Verify with synthetic secrets rather than live credentials. |
| Advanced regex search/login match aborts or truncates | Check [`oxideterm-user-regex` budgets](../../crates/foundation/oxideterm-user-regex/src/budget.rs) (`RegexProfile::{LoginPrevious, TerminalSearch, EditorSearch}`). Lookaround and backreference patterns run linear-first with strict pattern-byte, capture, backtrack, haystack-byte, hit, eval, and soft-deadline limits (`250ms` for login previous-output matching, `1000ms` for terminal/editor search) and trip a circuit breaker on exhaustion. Live triggers, prompts, TOTP, highlights, and semantic coloring remain strictly linear. |
| Startup workspace layout restore drops tabs or shows unexpected placeholders | Inspect `workspaces/last_layout.json` beside `settings.json` and [`layout_persistence.rs`](../../crates/foundation/oxideterm-workspace/src/layout_persistence.rs) (schema v1, capped at 512 KiB, 64 tabs, split depth 8). Check the **Restore last workspace on startup** policy (`Off` / `Restore tab layout` / `Restore and reconnect`): local tabs reopen immediately, while remote tabs restore as non-credentialed placeholders unless non-interactive auto-reconnect is admitted. |
| Terminal cells, images or cursor are wrong | Compare the original synthetic byte sequence against the parser/grid output and then the viewport snapshot. Record terminal size, alternate screen, theme and font. See [SSH terminal parsing](ssh-terminal-parsing.md), [Kitty graphics](kitty-graphics-compatibility.md), and [Sixel](sixel-graphics-compatibility.md). |
| Window, IME, pointer capture or renderer fails | Compare the same build with `OXIDETERM_RENDER_PROFILE=compatibility` for rendering symptoms. For pointer/IME, capture focus and event order; on Linux include Wayland or X11, GPU and driver. Use the [GPUI backend map](gpui.md#platform-ownership-map) after you locate the layer. |

## Trace A Remote Desktop Freeze

Launch the native binary with `OXIDETERM_REMOTE_DESKTOP_DIAGNOSTICS=1` and collect stderr, which is separate from the desktop log. Match `remote-desktop-render` lines from [session delivery](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/lifecycle.rs) to `remote-desktop-paint` lines from [the viewer](../../crates/desktop/oxideterm-gpui-remote-desktop/src/view.rs). A recovery request with no fresh base frame points toward queue/transport delivery; applied updates with stalled texture uploads point toward presentation. Compare the frame generation and dimensions on both sides before attributing a freeze to the renderer.

Separate frame transport from video decode policy when diagnosing black frames, high CPU, or fallback jitter:

- **Zero-copy shared memory vs. stdio fallback:** Current peers negotiate host-created shared-memory BGRA mappings (up to 4 slots in [`oxideterm-remote-surface`](../../crates/desktop/oxideterm-remote-surface/src/lib.rs)) with native Metal/D3D11/WGPU surfaces, while older helper peers fall back to stdio frame transport. Record whether the helper negotiated shared memory or fell back to stdio.
- **GPU decode policy and fallback diagnostics:** Inspect the active `VideoDecodePreference` (`Auto`, `PreferHardware`, `SoftwareOnly`) and `RemoteDesktopHelperEvent::VideoDecodeStatus` handled in [`session/decode.rs`](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/decode.rs). Note the reported backend, codec, fallback count, and attention state (`Unavailable`, `ResourceLimit`, `Failed`, or `ReconnectRequired`) before blaming the viewer compositor.

Include the RDP/VNC/SPICE plugin version and server, active displays, scales and lid state, the remote size, and whether the request was a local stretch, remote viewport resize or multi-monitor topology change. Use remote and local screenshots to separate cropped capture from viewer geometry. See [remote desktop ownership and capabilities](remote-desktop.md) for negotiated input/audio/clipboard limits.

## Measure Performance At The Fault Boundary

Record the baseline commit, host, command, dimensions, renderer profile and sample duration. Repeat the same workload after the change. The [terminal benchmark README](../../benchmark/README.md) describes the workloads; [performance and benchmarking](performance-and-benchmarking.md) explains how to compare the results. Decide whether the cost comes from model/parsing work, GPUI invalidation/layout/paint or the native renderer before adjusting any of them.
