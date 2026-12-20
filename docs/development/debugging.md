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

Open **Settings → Help → Diagnostics → Log Directory** to find the active desktop log. [The logging code](../../crates/app/oxideterm-gpui-app/src/logging.rs) writes `logs/oxideterm-native.log` beside the active `settings.json`, caps it at 10 MiB and compacts older lines. Rust panics also produce a separate `oxideterm-native-crash.log` with a redacted panic payload and backtrace, capped at 2 MiB.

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
| Terminal cells, images or cursor are wrong | Compare the original synthetic byte sequence against the parser/grid output and then the viewport snapshot. Record terminal size, alternate screen, theme and font. See [SSH terminal parsing](ssh-terminal-parsing.md), [Kitty graphics](kitty-graphics-compatibility.md), and [Sixel](sixel-graphics-compatibility.md). |
| Window, IME, pointer capture or renderer fails | Compare the same build with `OXIDETERM_RENDER_PROFILE=compatibility` for rendering symptoms. For pointer/IME, capture focus and event order; on Linux include Wayland or X11, GPU and driver. Use the [GPUI backend map](gpui-pre.md#platform-ownership-map) after you locate the layer. |

## Trace A Remote Desktop Freeze

Launch the native binary with `OXIDETERM_REMOTE_DESKTOP_DIAGNOSTICS=1` and collect stderr, which is separate from the desktop log. Match `remote-desktop-render` lines from [session delivery](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/lifecycle.rs) to `remote-desktop-paint` lines from [the viewer](../../crates/desktop/oxideterm-gpui-remote-desktop/src/view.rs). A recovery request with no fresh base frame points toward queue/transport delivery; applied updates with stalled texture uploads point toward presentation. Compare the frame generation and dimensions on both sides before attributing a freeze to the renderer.

Include the RDP/VNC/SPICE plugin version and server, active displays, scales and lid state, the remote size, and whether the request was a local stretch, remote viewport resize or multi-monitor topology change. Use remote and local screenshots to separate cropped capture from viewer geometry. See [remote desktop ownership and capabilities](remote-desktop.md) for negotiated input/audio/clipboard limits.

## Measure Performance At The Fault Boundary

Record the baseline commit, host, command, dimensions, renderer profile and sample duration. Repeat the same workload after the change. The [terminal benchmark README](../../benchmark/README.md) describes the workloads; [performance and benchmarking](performance-and-benchmarking.md) explains how to compare the results. Decide whether the cost comes from model/parsing work, GPUI invalidation/layout/paint or the native renderer before adjusting any of them.
