# Crate Map

[简体中文](zh-Hans/crate-map.md)

Use the [workspace manifest](../../Cargo.toml) to confirm the package name, membership and dependency source. The default member is `oxideterm-gpui-app`; it is not the default home for new code.

## Find a package by domain

Start in `crates/<domain>/<package>`. A feature's GPUI views and backend live in the same directory but compile as separate packages. For example, `transfer/` contains both `oxideterm-gpui-sftp` and `oxideterm-sftp`. Use `cargo check -p oxideterm-gpui-sftp` from the repository root.

| Under `crates/` | Contents |
| --- | --- |
| `app/`, `ui/` | Desktop, browser and CLI entry points; shared shell, controls, themes and rendering policy |
| `terminal/`, `connection/`, `transfer/`, `desktop/` | Terminal engine and tools, transports and forwarding, files and transfers, remote desktops |
| `editor/`, `database/`, `ai/`, `plugin/` | Editor and IDE, SQLite and plugin database workbench, AI and MCP, plugin runtime and management |
| `security/`, `settings/`, `media/`, `foundation/` | Credentials and audit, preferences and sync, media, shared infrastructure |
| `vendor/`, `gpui/`, `fernomade/` | Maintained forks of russh-sftp and suppaftp; GPUI and Fernomade retain their own layouts |

Register members and local dependency paths in the root manifest. In callers, inherit dependencies with `workspace = true` and keep platform conditions, optional flags and feature selection at the usage site.

## Put new behavior with its owner

| Change | Owner |
| --- | --- |
| Validation, storage, protocol handling, or a service that can run without a window | A domain crate, `oxideterm-*` without GPUI dependencies. Keep the state transitions and workers with the data they operate on. |
| An independent page, panel, editor, or dialog | An existing or new `oxideterm-gpui-*` feature crate. It owns its entity, drafts, list/cache state, `impl Render`, and local `cx.notify()`. Group related view handles rather than adding a field to `WorkspaceApp` for every dialog. |
| A reusable control or a workspace interaction shared by hosts | [GPUI UI primitives](../../crates/ui/oxideterm-gpui-ui/src) for controls; [GPUI shell](../../crates/ui/oxideterm-gpui-shell/src) for chrome, tabs, split interactions, shortcuts and shared workspace UI. |
| A native window action, new mount, focus/IME route, global shortcut, or runtime binding | [Desktop workspace](../../crates/app/oxideterm-gpui-app/src/workspace). Keep window and tab/pane orchestration, active node/session registries and narrow `HostBridge` or window-request adapters here. |

Feature crates do not depend on `oxideterm-gpui-app`. Mount their entities as views and pass host services or typed requests across the boundary. Do not turn feature updates into full-window invalidation with `cx.observe(..., |_, _, cx| cx.notify())` in [root initialization](../../crates/app/oxideterm-gpui-app/src/workspace/root/init.rs). Start from the full implementation of a similar interaction; see [GPUI product UI](gpui-product-ui.md) and the [crate responsibility guide](../../.agents/skills/split-crate-by-responsibility/SKILL.md).

Some desktop integrations still live in the app, including [plugin management](../../crates/app/oxideterm-gpui-app/src/workspace/plugin_manager.rs) and parts of [settings](../../crates/app/oxideterm-gpui-app/src/workspace/settings). These are source entry points, not templates for adding new feature state to the root.

## Host entry points

- **Desktop:** [app startup](../../crates/app/oxideterm-gpui-app/src/main.rs) mounts the [native workspace window](../../crates/app/oxideterm-gpui-app/src/workspace/window_shell.rs). [Tab state](../../crates/app/oxideterm-gpui-app/src/workspace/tabs/entity.rs) tracks pages, panes and window mounts. The [workspace model](../../crates/foundation/oxideterm-workspace/src/lib.rs) defines `TabKind` and `PaneNode`; the [shared shell](../../crates/ui/oxideterm-gpui-shell/src/panes.rs) renders the split tree.
- **Browser:** [boot](../../crates/app/oxideterm-gpui-web/src/boot.rs) mounts the browser [workspace host](../../crates/app/oxideterm-gpui-web/src/host.rs) using [platform selection](../../crates/ui/oxideterm-gpui-platform/src/lib.rs). Without a gateway URL it starts Demo; with a gateway it uses the [WSS message adapter](../../crates/app/oxideterm-gpui-web/src/transport.rs). Browser-granted local directories and [BLE](../../crates/app/oxideterm-gpui-web/src/ble.rs) are independent of that socket. Shared views do not imply shared service availability.
- **Framework:** [GPUI vendor maintenance](gpui.md) explains the locally patched core, platform/render packages and Linux XIM crates. Start in the owning product layer for product behavior. The `russh` patch is an external Git revision in the workspace manifest; [`russh-sftp`](../../crates/vendor/russh-sftp) is a local workspace package. The [terminal engine](../../crates/terminal/oxideterm-terminal-engine/UPSTREAM.md) and [Fernomade](../../crates/fernomade/state/UPSTREAM.md) share the byte scanner.

## Follow a feature from the view to its service

| Area | Feature or host entry | Domain owner and boundary |
| --- | --- | --- |
| Terminal input, selection and paint | [Shared terminal canvas](../../crates/terminal/oxideterm-gpui-terminal-view/src), [desktop canvas adapter](../../crates/terminal/oxideterm-gpui-terminal/src/terminal_view.rs), [Web session dispatch](../../crates/app/oxideterm-gpui-web/src/terminal.rs) | [Native terminal sessions](../../crates/terminal/oxideterm-terminal/src) drive [native PTYs](../../crates/terminal/oxideterm-pty/src) and session delivery. [Engine](../../crates/terminal/oxideterm-terminal-engine), [emulator](../../crates/terminal/oxideterm-terminal-emulator/src), [terminal model](../../crates/terminal/oxideterm-terminal-model/src), [grid](../../crates/terminal/oxideterm-terminal-engine/core/src/grid) and [graphics](../../crates/terminal/oxideterm-terminal-graphics/src) own parser state, snapshots and image protocol state without owning panes. |
| SSH, jump hosts and reconnect | [Runtime entity](../../crates/connection/oxideterm-gpui-ssh-runtime/src/runtime.rs), [terminal creation](../../crates/app/oxideterm-gpui-app/src/workspace/tabs/create.rs) | [SSH](../../crates/connection/oxideterm-ssh/src) owns node routing, session registry, authenticated connections and channels. [SSH launch](../../crates/connection/oxideterm-ssh-launch/src), [connections](../../crates/connection/oxideterm-connections/src), and [network proxy](../../crates/connection/oxideterm-network-proxy/src) own their launch, catalog and routing contracts. |
| SFTP, file manager and forwarding | [SFTP views](../../crates/transfer/oxideterm-gpui-sftp/src), [file manager](../../crates/transfer/oxideterm-gpui-file-manager/src), [forwards UI](../../crates/connection/oxideterm-gpui-forwards/src) | [SFTP](../../crates/transfer/oxideterm-sftp/src), [local files](../../crates/transfer/oxideterm-local-files/src), [FTP](../../crates/transfer/oxideterm-ftp/src), and [forwarding](../../crates/connection/oxideterm-forwarding/src) own file and transport behavior. [ForwardingRuntimeService](../../crates/connection/oxideterm-forwarding/src/service.rs) retains listeners and SSH consumer bindings independently of page mounts. |
| IDE and shared editor | [IDE surface](../../crates/editor/oxideterm-gpui-ide/src/surface.rs), [desktop IDE adapter](../../crates/app/oxideterm-gpui-app/src/workspace/ide.rs), [shared editor](../../crates/editor/oxideterm-gpui-editor/src) | [IDE core](../../crates/editor/oxideterm-ide-core/src) owns project state and the filesystem contract; [IDE filesystem](../../crates/editor/oxideterm-ide-fs/src) binds local and remote backends. [Editor core](../../crates/editor/oxideterm-editor-core/src) owns text and cursors; [editor syntax](../../crates/editor/oxideterm-editor-syntax/src) owns syntax processing. |
| Database workbench and `db.*` plugin drivers | [Database workbench UI](../../crates/database/oxideterm-gpui-database/src/lib.rs), [virtualized DataGrid](../../crates/ui/oxideterm-gpui-datagrid/src/lib.rs), [SQLite workspace glue](../../crates/app/oxideterm-gpui-app/src/workspace/sqlite.rs), [plugin database bridge](../../crates/plugin/oxideterm-gpui-plugins/src/database_backend.rs) | [Database core](../../crates/database/oxideterm-db-core/src/lib.rs) defines the engine-agnostic `DatabaseBackend` contract, values, queries, mutations, and capabilities; [SQLite engine](../../crates/database/oxideterm-sqlite/src/lib.rs) owns `rusqlite` connections, schema introspection, staged transactional edits, ER layout, charts, and import/export. External drivers opt into `workbench: "database"` in the [connection manifest](../../crates/plugin/oxideterm-plugin-manifest/src/connection.rs) and route through `PluginDatabaseBackend` over the `db.*` protocol with host-managed ephemeral SSH tunnels and credential zeroization. |
| Remote desktop | [Desktop workspace adapter](../../crates/app/oxideterm-gpui-app/src/workspace/remote_desktop.rs), [viewer/session entity](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session.rs) | [Remote desktop](../../crates/desktop/oxideterm-remote-desktop/src) owns profiles, provider/helper contract and frame admission; [remote surface](../../crates/desktop/oxideterm-remote-surface/src/lib.rs) owns host-created shared-memory mappings and native GPU surface transport; [PCM audio](../../crates/media/oxideterm-pcm-audio/src) owns native audio I/O. Protocol implementations ship out of tree as RDP, VNC and SPICE plugins. |
| Host tools | [Host tools entity](../../crates/connection/oxideterm-gpui-host-tools/src/entity.rs), [host capture/command boundary](../../crates/connection/oxideterm-gpui-host-tools/src/bridge.rs) | [Connection monitor](../../crates/connection/oxideterm-connection-monitor/src) owns commands, discovery and parsing for Docker, Podman, nerdctl, WSL container CLI (`wslc`) and Redis. [`oxideterm-docker`](../../crates/connection/oxideterm-docker/src) instead supports the separate [standalone container connection path](../../crates/app/oxideterm-gpui-app/src/workspace/standalone_connections.rs). |
| Plugin installation and discovery | [Desktop plugin lifecycle](../../crates/app/oxideterm-gpui-app/src/workspace/plugin_lifecycle), [discovery workspace adapter](../../crates/app/oxideterm-gpui-app/src/workspace/discovery.rs) | [Manifest](../../crates/plugin/oxideterm-plugin-manifest/src), [registry](../../crates/plugin/oxideterm-plugin-registry/src), [host API](../../crates/plugin/oxideterm-plugin-host-api/src), [process protocol](../../crates/plugin/oxideterm-plugin-protocol/src) and [WASM runtime](../../crates/plugin/oxideterm-plugin-wasm-runtime/src) have distinct roles. [Discovery](../../crates/connection/oxideterm-discovery/src) owns the discovered catalog and origin model; discovery results are not automatically saved profiles. |
| AI, ACP and Public MCP | [AI feature UI](../../crates/ai/oxideterm-gpui-ai/src), [Public MCP workspace dispatch](../../crates/app/oxideterm-gpui-app/src/workspace/public_mcp.rs) | [AI](../../crates/ai/oxideterm-ai/src) and [AI tasks](../../crates/ai/oxideterm-ai-tasks/src) own model and run coordination; [ACP host tools](../../crates/ai/oxideterm-acp-host-tools/src) and [Public MCP host](../../crates/ai/oxideterm-public-mcp-host/src) are separate adapters. [Public MCP](../../crates/ai/oxideterm-public-mcp/src) owns the public service, authorization, broker and opaque handles. |
| Settings, storage and sync | [Settings views](../../crates/settings/oxideterm-gpui-settings-view/src), [cloud-sync surface](../../crates/settings/oxideterm-gpui-cloud-sync/src), [live-owner delivery](../../crates/app/oxideterm-gpui-app/src/workspace/cloud_sync/delivery.rs) | [Settings](../../crates/settings/oxideterm-settings/src) owns persisted values and [settings model](../../crates/settings/oxideterm-settings-model/src) supplies view-facing settings models. [Secret store](../../crates/security/oxideterm-secret-store/src) owns credentials; [cloud sync](../../crates/settings/oxideterm-cloud-sync/src) owns synchronization and publication. |
| Localization, design and audit | [Locale catalogs](../../crates/foundation/oxideterm-i18n/locales), [theme tokens](../../crates/ui/oxideterm-theme/src), [audit views](../../crates/security/oxideterm-gpui-audit/src) | [I18n](../../crates/foundation/oxideterm-i18n/src) handles lookup and interpolation; [audit](../../crates/security/oxideterm-audit/src) and [terminal recording](../../crates/terminal/oxideterm-terminal-recording/src) are separate storage contracts. |

## Find the supporting crate

### Connection setup and transports

| Crate | Responsibility |
| --- | --- |
| [`oxideterm-gpui-ssh-runtime`](../../crates/connection/oxideterm-gpui-ssh-runtime/src/lib.rs) | [Workspace nodes](../../crates/connection/oxideterm-gpui-ssh-runtime/src/nodes.rs) maintain saved connection indexes and non-secret metadata. The [runtime entity](../../crates/connection/oxideterm-gpui-ssh-runtime/src/runtime.rs) owns terminal consumer registration, node events, probes and reconnect jobs. |
| [`oxideterm-session-adapter`](../../crates/connection/oxideterm-session-adapter/src/lib.rs) | Converts saved connection records and settings into runtime configuration, including SSH authentication, SSH/RDP proxy settings, and SFTP session settings. Loads saved secrets when the runtime needs them. [Route matching](../../crates/connection/oxideterm-session-adapter/src/routes.rs) and [session tree reconstruction](../../crates/connection/oxideterm-session-adapter/src/restore.rs) are independent of GPUI. |
| [`oxideterm-local-command`](../../crates/connection/oxideterm-local-command/src/lib.rs) | Runs user-authored local pre-connect commands with timeout and cancellation. |
| [`oxideterm-backend-classification`](../../crates/foundation/oxideterm-backend-classification/src/lib.rs) | Maps I/O kinds and backend error messages to shared error categories for SSH-adjacent features. |
| [`oxideterm-security-key`](../../crates/security/oxideterm-security-key/src/lib.rs) | Owns the bounded private signing protocol and client between SSH authentication and the FIDO provider. |
| [`oxideterm-mosh`](../../crates/connection/oxideterm-mosh/src/lib.rs) | Bootstraps Mosh over dedicated SSH, then owns the plugin process for the UDP session. |
| [`oxideterm-ble`](../../crates/connection/oxideterm-ble/src/lib.rs) | Enumerates native Bluetooth LE adapters, discovers and resolves devices, and inspects GATT services. The [terminal runtime](../../crates/terminal/oxideterm-terminal/src/session/ble.rs) owns the terminal session. |
| [`oxideterm-x11-forwarding`](../../crates/connection/oxideterm-x11-forwarding/src/lib.rs) | Resolves X11 displays and authority, handles setup authentication, and bridges streams to local X servers. [SSH transport](../../crates/connection/oxideterm-ssh/src/transport/x11.rs) owns channel wiring. |
| [`oxideterm-wsl-graphics`](../../crates/terminal/oxideterm-wsl-graphics/src/lib.rs) | Handles `wsl.exe` commands and WSLg detection, and manages backend processes for WSL app and desktop sessions. |

### Terminal text and stream protocols

| Crate | Responsibility |
| --- | --- |
| [`oxideterm-terminal-encoding`](../../crates/terminal/oxideterm-terminal-encoding/src/lib.rs) | Decodes terminal output incrementally, encodes input, and detects likely encoding mismatches. |
| [`oxideterm-terminal-unicode`](../../crates/terminal/oxideterm-terminal-unicode/src/lib.rs) | Groups terminal cells into grapheme clusters and maps logical columns to and from bidirectional display order. |
| [`oxideterm-terminal-semantic`](../../crates/terminal/oxideterm-terminal-semantic/src/lib.rs) | Validates and compiles semantic schemes and classifies terminal text into byte spans and roles. The renderer chooses the colors. |
| [`oxideterm-terminal-triggers`](../../crates/terminal/oxideterm-terminal-triggers/src/lib.rs) | Stores versioned trigger rules, scans decoded output with bounded buffering, and expands matched action templates. The runtime dispatches actions. |
| [`oxideterm-terminal-lens`](../../crates/terminal/oxideterm-terminal-lens/src/lib.rs) | Parses command output into structured lens documents and terminal command outlines without executing commands or accessing the host. |
| [`oxideterm-user-regex`](../../crates/foundation/oxideterm-user-regex/src/lib.rs) | Provides linear-first user regex matching with opt-in bounded `fancy-regex` lookaround/backreferences, strict backtrack/input/capture budgets, and cancellation for SSH login previous-output matching, terminal search, and editor Find & Replace. |
| [`oxideterm-environment`](../../crates/foundation/oxideterm-environment/src/lib.rs) | Supplies working-directory inference and local/SSH probe logic for Git, project metadata, and archive tools. Callers own command execution. |
| [`oxideterm-tmux`](../../crates/terminal/oxideterm-tmux/src/lib.rs) | Parses tmux control-mode events, output, and layouts; the existing PTY or SSH channel retains transport ownership. |
| [`oxideterm-modem-transfer`](../../crates/transfer/oxideterm-modem-transfer/src/lib.rs) | Detects and processes X/Y/ZMODEM transfers on raw terminal bytes without direct filesystem I/O. |
| [`oxideterm-trzsz`](../../crates/transfer/oxideterm-trzsz/src/lib.rs) | Handles trzsz protocol transfers, guarded local file I/O, and cleanup of owner-scoped transfer handles. |

### Desktop features and rendering

| Crate | Responsibility |
| --- | --- |
| [`oxideterm-desktop-presence`](../../crates/app/oxideterm-desktop-presence/src/lib.rs) | Owns the Windows notification-area icon and macOS menu-bar status item. The app routes window and menu actions. |
| [`oxideterm-gpui-background`](../../crates/media/oxideterm-gpui-background/src/lib.rs) | Owns GPUI background layout, the static image cache, previews, and native-window playback. |
| [`oxideterm-gpui-datagrid`](../../crates/ui/oxideterm-gpui-datagrid/src/lib.rs) | Owns virtualized tabular grids, cell selection, clipboard tickets (`GridCopyTicket`), and column resizing shared by the database workbench and declarative plugin surfaces; sorting and edits remain typed requests to the snapshot owner. |
| [`oxideterm-pixels`](../../crates/media/oxideterm-pixels/src/lib.rs) | Provides SIMD-accelerated packed 4-byte pixel transforms (`SwapRedBlue`, `RgbaToOpaqueBgra`, `ForceOpaque`) across NEON and x86_64 for remote desktop and media pipelines. |
| [`oxideterm-remote-surface`](../../crates/desktop/oxideterm-remote-surface/src/lib.rs) | Owns host-created shared-memory pixel mappings and native GPU surface transport (Metal, D3D11, Vulkan/DMA-BUF) between helper processes and the desktop viewer; frame ordering, epochs, and pixel formats stay in `oxideterm-remote-desktop`. |
| [`oxideterm-gpui-onboarding`](../../crates/ui/oxideterm-gpui-onboarding/src/lib.rs) | Owns the first-run view, step layout and transitions, and localized refreshes. |
| [`oxideterm-gpui-quick-commands`](../../crates/terminal/oxideterm-gpui-quick-commands/src/lib.rs) | Owns the quick-command dock, manager, and editor. The host handles terminal execution and native input. |
| [`oxideterm-render-policy`](../../crates/ui/oxideterm-render-policy/src/lib.rs) | Resolves a render profile against detected graphics capabilities to set effects, image budgets, and terminal drain limits. |
| [`oxideterm-notification-center`](../../crates/foundation/oxideterm-notification-center/src/lib.rs) | Owns bounded in-memory notification and runtime event-log state, including filtering and read status. |

### Storage and content services

| Crate | Responsibility |
| --- | --- |
| [`oxideterm-app-lock`](../../crates/security/oxideterm-app-lock/src/lib.rs) | Persists and checks the workspace lock password verifier and exposes platform biometric authentication. |
| [`oxideterm-atomic-file`](../../crates/foundation/oxideterm-atomic-file/src/lib.rs) | Provides durable atomic file writes and replacement, plus durable removal and directory sync. Callers own data formats. |
| [`oxideterm-db-core`](../../crates/database/oxideterm-db-core/src/lib.rs) | Defines engine-independent database workbench contracts (`DatabaseBackend`, values, schema metadata, query requests, mutation batches, and structured error codes) shared by local SQLite and plugin drivers. |
| [`oxideterm-sqlite`](../../crates/database/oxideterm-sqlite/src/lib.rs) | Pure-domain SQLite engine owning `rusqlite` connections, SQL execution, staged edits, visual DDL, ER auto-layout, BI charts, search/diff, codegen, snippets, and import/export without GPUI dependencies. |
| [`oxideterm-gpui-database`](../../crates/database/oxideterm-gpui-database/src/lib.rs) | Native database workbench UI owning tab-scoped sessions (`SqliteWorkbenchEntity` / `DatabaseWorkbenchEntity`), object tree, SQL editor integration, inspector, ER diagram, and DBA views across SQLite and `db.*` plugins. |
| [`oxideterm-preview`](../../crates/transfer/oxideterm-preview/src/lib.rs) | Owns file preview classification, asset lifetimes, and media backend state shared by SFTP, the local file manager, and Remote IDE. |
| [`oxideterm-skills`](../../crates/ai/oxideterm-skills/src/lib.rs) | Parses Agent Skills and owns native skill discovery, cataloging, and bounded content loading. |

## Trace the boundary that failed

1. Find the identity that scopes the operation: pane, node, file endpoint, project, desktop session, or Public MCP handle. A tab title and the currently focused pane are not substitutes.
2. Follow the callback to the feature entity or host adapter, then to the service that owns the operation. Find the cancellation path and the identity/version check on result delivery before editing either end.
3. Locate the smallest check that exercises that contract. For instance, a stale IDE save belongs near [save completion](../../crates/editor/oxideterm-gpui-ide/src/surface/editor_actions.rs); a stale frame belongs near the [frame queue](../../crates/desktop/oxideterm-remote-desktop/src/frame_queue.rs). A slow terminal draw starts at the [shared paint path](../../crates/terminal/oxideterm-gpui-terminal-view/src/element/paint.rs), not at SSH authentication.

Use `cargo tree -p <package>` when dependency direction is unclear. For long-running work, see [runtime ownership](runtime-ownership.md); for choosing a check, see [verification](verification.md).
